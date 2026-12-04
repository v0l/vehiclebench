package io.v0l.vehiclebench

import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.util.concurrent.LinkedBlockingDeque
import java.util.concurrent.TimeUnit

interface Port {
    fun write(bytes: ByteArray)
    fun read(waitMs: Int): ByteArray?
    fun close()
}

interface GattPort : Port {
    fun services(): String
    fun start(service: String, notify: String, write: String, withResponse: Boolean)
}

interface UsbPort {
    fun iface(): Int
    fun maxPacket(): Int
    fun control(requestType: Int, request: Int, value: Int, index: Int, data: ByteArray, length: Int, timeoutMs: Int): ByteArray
    fun bulkOut(data: ByteArray, timeoutMs: Int)
    fun bulkIn(max: Int, timeoutMs: Int): ByteArray?
    fun close()
}

class Inbox {
    private val queue = LinkedBlockingDeque<ByteArray>()
    @Volatile private var ended = false

    fun put(bytes: ByteArray) {
        if (bytes.isNotEmpty()) queue.put(bytes)
    }

    fun pushFront(bytes: ByteArray) {
        if (bytes.isNotEmpty()) queue.putFirst(bytes)
    }

    fun end() {
        ended = true
        queue.put(END)
    }

    fun take(waitMs: Int): ByteArray? {
        val got = queue.poll(waitMs.toLong().coerceAtLeast(1), TimeUnit.MILLISECONDS)
        if (got === END) {
            queue.putFirst(END)
            return null
        }
        if (got == null) return if (ended && queue.isEmpty()) null else EMPTY
        return got
    }

    companion object {
        val EMPTY = ByteArray(0)
        private val END = ByteArray(0)
    }
}

open class StreamPort(
    input: InputStream,
    private val output: OutputStream,
    private val closer: () -> Unit,
) : Port {
    protected val inbox = Inbox()

    init {
        Thread({
            val buf = ByteArray(1024)
            try {
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    inbox.put(buf.copyOf(n))
                }
            } catch (e: IOException) {
            }
            inbox.end()
        }, "vehiclebench-port").start()
    }

    override fun write(bytes: ByteArray) {
        output.write(bytes)
        output.flush()
    }

    override fun read(waitMs: Int): ByteArray? = inbox.take(waitMs)

    override fun close() {
        try {
            closer()
        } catch (e: IOException) {
        }
    }
}

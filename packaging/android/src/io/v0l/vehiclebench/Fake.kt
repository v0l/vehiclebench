package io.v0l.vehiclebench

import java.io.IOException
import java.net.InetSocketAddress
import java.net.Socket

object FakePorts {
    private const val FFF0 = "0000fff0-0000-1000-8000-00805f9b34fb"
    private const val FFF1 = "0000fff1-0000-1000-8000-00805f9b34fb"
    private const val FFF2 = "0000fff2-0000-1000-8000-00805f9b34fb"

    fun socket(target: String): Socket {
        val host = target.substringBeforeLast(':')
        val port = target.substringAfterLast(':').toIntOrNull() ?: throw IOException("fake target $target has no port")
        val s = Socket()
        s.connect(InetSocketAddress(host, port), 3000)
        s.tcpNoDelay = true
        return s
    }

    fun tcp(target: String): Port {
        val s = socket(target)
        return StreamPort(s.getInputStream(), s.getOutputStream()) { s.close() }
    }

    fun gatt(target: String): GattPort {
        val s = socket(target)
        return object : StreamPort(s.getInputStream(), s.getOutputStream(), { s.close() }), GattPort {
            private var started = false

            override fun services(): String =
                "S 00001800-0000-1000-8000-00805f9b34fb\nC 00002a00-0000-1000-8000-00805f9b34fb 2\n" +
                    "S $FFF0\nC $FFF1 16\nC $FFF2 12\n"

            override fun start(service: String, notify: String, write: String, withResponse: Boolean) {
                if (service != FFF0 || notify != FFF1 || write != FFF2) throw IOException("fake LE adapter has no $service")
                started = true
            }

            override fun write(bytes: ByteArray) {
                if (!started) throw IOException("not started")
                if (bytes.size > 20) throw IOException("a Bluetooth LE write of ${bytes.size} bytes is over 20")
                super.write(bytes)
            }
        }
    }
}

class FakeUsb private constructor(private val chip: Chip, target: String) : UsbPort {
    class Chip(val name: String, val vid: String, val pid: String, val cdc: String)

    private val socket = FakePorts.socket(target)
    private val inbox = Inbox()
    private var configured = false

    init {
        Thread({
            val buf = ByteArray(256)
            try {
                val input = socket.getInputStream()
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    inbox.put(buf.copyOf(n))
                }
            } catch (e: IOException) {
            }
            inbox.end()
        }, "vehiclebench-fake-usb").start()
    }

    override fun iface(): Int = 0

    override fun maxPacket(): Int = 64

    override fun control(requestType: Int, request: Int, value: Int, index: Int, data: ByteArray, length: Int, timeoutMs: Int): ByteArray {
        val baudSet = when (chip.name) {
            "CDC" -> requestType == 0x21 && request == 0x20 && data.size == 7
            "FTDI" -> requestType == 0x40 && request == 0x03
            "CH340" -> requestType == 0x40 && request == 0x9A && value == 0x1312
            else -> requestType == 0x41 && request == 0x1E && data.size == 4
        }
        if (baudSet) configured = true
        return if (requestType and 0x80 != 0) ByteArray(length) { 0x31 } else ByteArray(0)
    }

    override fun bulkOut(data: ByteArray, timeoutMs: Int) {
        if (!configured) throw IOException("${chip.name}: bytes sent before the baud rate was set")
        val out = socket.getOutputStream()
        out.write(data)
        out.flush()
    }

    override fun bulkIn(max: Int, timeoutMs: Int): ByteArray? {
        val room = if (chip.name == "FTDI") minOf(max, 64) - 2 else max
        val got = inbox.take(timeoutMs) ?: return null
        val bytes = got.copyOf(minOf(got.size, room.coerceAtLeast(1)))
        if (bytes.size < got.size) inbox.pushFront(got.copyOfRange(bytes.size, got.size))
        return if (chip.name == "FTDI") byteArrayOf(0x01, 0x60) + bytes else bytes
    }

    override fun close() {
        socket.close()
    }

    companion object {
        val CHIPS = listOf(
            Chip("CDC", "04d8", "000a", "1"),
            Chip("FTDI", "0403", "6001", "0"),
            Chip("CH340", "1a86", "7523", "0"),
            Chip("CP210x", "10c4", "ea60", "0"),
        )

        fun open(target: String, name: String): FakeUsb {
            val chip = CHIPS.firstOrNull { it.name == name } ?: throw IOException("no fake chip $name")
            return FakeUsb(chip, target)
        }
    }
}

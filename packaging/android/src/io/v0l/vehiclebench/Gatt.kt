package io.v0l.vehiclebench

import android.annotation.SuppressLint
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothGatt
import android.bluetooth.BluetoothGattCallback
import android.bluetooth.BluetoothGattCharacteristic
import android.bluetooth.BluetoothGattDescriptor
import android.bluetooth.BluetoothProfile
import android.content.Context
import java.io.IOException
import java.util.UUID
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

@SuppressLint("MissingPermission")
@Suppress("DEPRECATION")
class Gatt private constructor(context: Context, device: BluetoothDevice, private val waitMs: Int) : GattPort {
    private val inbox = Inbox()
    private val events = LinkedBlockingQueue<String>()
    private var notifyUuid: UUID? = null
    private var writeChar: BluetoothGattCharacteristic? = null
    private val gatt: BluetoothGatt

    private val callback = object : BluetoothGattCallback() {
        override fun onConnectionStateChange(g: BluetoothGatt, status: Int, newState: Int) {
            if (newState == BluetoothProfile.STATE_CONNECTED && status == BluetoothGatt.GATT_SUCCESS) {
                events.put("connected")
            } else if (newState == BluetoothProfile.STATE_DISCONNECTED) {
                events.put("disconnected $status")
                inbox.end()
            }
        }

        override fun onServicesDiscovered(g: BluetoothGatt, status: Int) {
            events.put("services $status")
        }

        override fun onDescriptorWrite(g: BluetoothGatt, d: BluetoothGattDescriptor, status: Int) {
            events.put("descriptor $status")
        }

        override fun onCharacteristicWrite(g: BluetoothGatt, c: BluetoothGattCharacteristic, status: Int) {
            events.put("write $status")
        }

        override fun onCharacteristicChanged(g: BluetoothGatt, c: BluetoothGattCharacteristic) {
            if (c.uuid == notifyUuid) c.value?.let { inbox.put(it.copyOf()) }
        }
    }

    init {
        gatt = device.connectGatt(context, false, callback, BluetoothDevice.TRANSPORT_LE)
            ?: throw IOException("Android refused to open a Bluetooth LE connection")
        expect("connected", "the adapter did not accept a Bluetooth LE connection")
        if (!gatt.discoverServices()) fail("could not ask the adapter for its services")
        expect("services 0", "the adapter did not list its services")
    }

    private fun fail(why: String): Nothing {
        gatt.close()
        throw IOException(why)
    }

    private fun expect(prefix: String, why: String) {
        while (true) {
            val e = events.poll(waitMs.toLong(), TimeUnit.MILLISECONDS) ?: fail("$why within ${waitMs / 1000} s")
            if (e.startsWith(prefix)) return
            if (e.startsWith("disconnected")) fail("$why: it disconnected")
        }
    }

    override fun services(): String {
        val out = StringBuilder()
        for (s in gatt.services) {
            out.append("S ").append(s.uuid).append('\n')
            for (c in s.characteristics) out.append("C ").append(c.uuid).append(' ').append(c.properties).append('\n')
        }
        return out.toString()
    }

    override fun start(service: String, notify: String, write: String, withResponse: Boolean) {
        val s = gatt.getService(UUID.fromString(service)) ?: throw IOException("service $service vanished")
        val n = s.getCharacteristic(UUID.fromString(notify)) ?: throw IOException("characteristic $notify vanished")
        val w = s.getCharacteristic(UUID.fromString(write)) ?: throw IOException("characteristic $write vanished")
        w.writeType = if (withResponse) BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT
        else BluetoothGattCharacteristic.WRITE_TYPE_NO_RESPONSE
        notifyUuid = n.uuid
        writeChar = w
        if (!gatt.setCharacteristicNotification(n, true)) throw IOException("the adapter refused notifications")
        val cccd = n.getDescriptor(CCCD)
        if (cccd != null) {
            val indicate = n.properties and BluetoothGattCharacteristic.PROPERTY_NOTIFY == 0
            cccd.value = if (indicate) BluetoothGattDescriptor.ENABLE_INDICATION_VALUE
            else BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE
            if (!gatt.writeDescriptor(cccd)) throw IOException("could not turn on notifications")
            expect("descriptor 0", "the adapter did not turn on notifications")
        }
    }

    override fun write(bytes: ByteArray) {
        val w = writeChar ?: throw IOException("not started")
        w.value = bytes
        if (!gatt.writeCharacteristic(w)) throw IOException("Android refused the write")
        if (w.writeType == BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT) {
            expect("write 0", "the adapter did not confirm a write")
        }
    }

    override fun read(waitMs: Int): ByteArray? = inbox.take(waitMs)

    override fun close() {
        gatt.disconnect()
        gatt.close()
        inbox.end()
    }

    companion object {
        val CCCD: UUID = UUID.fromString("00002902-0000-1000-8000-00805f9b34fb")

        fun open(context: Context, device: BluetoothDevice, waitMs: Int): Gatt = Gatt(context, device, waitMs)
    }
}

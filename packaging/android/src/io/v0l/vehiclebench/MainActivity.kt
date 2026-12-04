package io.v0l.vehiclebench

import android.Manifest
import android.annotation.SuppressLint
import android.app.NativeActivity
import android.app.PendingIntent
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothManager
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanResult
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.hardware.usb.UsbManager
import android.media.AudioManager
import android.media.ToneGenerator
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import java.io.IOException
import java.util.UUID

@SuppressLint("MissingPermission")
class MainActivity : NativeActivity() {
    @Volatile private var fake: String = ""

    override fun onCreate(savedInstanceState: android.os.Bundle?) {
        super.onCreate(savedInstanceState)
        if (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0) {
            fake = intent?.getStringExtra("fake") ?: ""
            if (fake.isNotEmpty()) Log.i(TAG, "debug build: fake adapters bridge to $fake")
        }
    }

    override fun onDestroy() {
        super.onDestroy()
        android.os.Process.killProcess(android.os.Process.myPid())
    }

    @Volatile private var picked: String = ""

    fun importDir(): String = java.io.File(filesDir, "imports").absolutePath

    fun askFile() {
        runOnUiThread {
            val intent = Intent(Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType("*/*")
            try {
                startActivityForResult(intent, ASK_FILE)
            } catch (e: Exception) {
                Log.w(TAG, "no document picker", e)
                picked = "cancel"
            }
        }
    }

    fun takePicked(): String {
        val now = picked
        picked = ""
        return now
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != ASK_FILE) return
        val uri = data?.data
        if (resultCode != RESULT_OK || uri == null) {
            picked = "cancel"
            return
        }
        picked = try {
            var name = ""
            contentResolver.query(uri, arrayOf(android.provider.OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
                if (it.moveToFirst()) name = it.getString(0) ?: ""
            }
            val fd = contentResolver.openFileDescriptor(uri, "r")!!.detachFd()
            "$fd\t${name.replace('\t', ' ').replace('\n', ' ')}"
        } catch (e: Exception) {
            Log.w(TAG, "cannot open the picked document", e)
            "cancel"
        }
    }

    fun extra(key: String): String = intent?.getStringExtra(key) ?: ""

    fun tone(ms: Int): Boolean {
        val audio = getSystemService(Context.AUDIO_SERVICE) as? AudioManager ?: return false
        if (audio.getStreamVolume(AudioManager.STREAM_MUSIC) == 0) return false
        return try {
            val generator = ToneGenerator(AudioManager.STREAM_MUSIC, 100)
            val started = generator.startTone(ToneGenerator.TONE_PROP_BEEP, ms)
            Log.i(TAG, "alert tone started=$started")
            Handler(Looper.getMainLooper()).postDelayed({ generator.release() }, ms.toLong() + 200)
            started
        } catch (e: RuntimeException) {
            Log.w(TAG, "cannot play the alert tone", e)
            false
        }
    }

    private fun adapter(): BluetoothAdapter? =
        (getSystemService(Context.BLUETOOTH_SERVICE) as? BluetoothManager)?.adapter

    private fun granted(p: String) = checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED

    private fun bluetoothPermissions(): Array<String> =
        if (Build.VERSION.SDK_INT >= 31) arrayOf(Manifest.permission.BLUETOOTH_CONNECT, Manifest.permission.BLUETOOTH_SCAN)
        else arrayOf(Manifest.permission.ACCESS_FINE_LOCATION)

    private fun mayConnect() = Build.VERSION.SDK_INT < 31 || granted(Manifest.permission.BLUETOOTH_CONNECT)

    private fun mayScan() = bluetoothPermissions().all { granted(it) }

    fun bluetoothState(): String {
        val a = adapter() ?: return "none"
        if (!mayConnect()) return "denied"
        return if (a.isEnabled) "ready" else "off"
    }

    fun askBluetooth() {
        runOnUiThread {
            val missing = bluetoothPermissions().filter { !granted(it) }
            if (missing.isNotEmpty()) {
                requestPermissions(missing.toTypedArray(), ASK_BLUETOOTH)
            } else if (adapter()?.isEnabled == false) {
                try {
                    startActivity(Intent(BluetoothAdapter.ACTION_REQUEST_ENABLE))
                } catch (e: Exception) {
                    Log.w(TAG, "cannot ask to turn Bluetooth on", e)
                }
            }
        }
    }

    private fun fakeList(kind: String): String {
        if (fake.isEmpty()) return ""
        return when (kind) {
            "rfcomm" -> "$FAKE_RFCOMM\tvehiclebench simulator (debug, TCP $fake)\n"
            "ble" -> "$FAKE_BLE\tvehiclebench simulator LE (debug, TCP $fake)\n"
            else -> FakeUsb.CHIPS.joinToString("") { "fake-usb-${it.name}\t${it.vid}\t${it.pid}\t${it.cdc}\t1\t${it.name} simulator (debug, TCP $fake)\n" }
        }
    }

    fun bondedDevices(): String {
        val out = StringBuilder(fakeList("rfcomm"))
        val a = adapter()
        if (a != null && mayConnect()) {
            for (d in a.bondedDevices ?: emptySet()) {
                val type = d.type
                if (type == android.bluetooth.BluetoothDevice.DEVICE_TYPE_LE) continue
                out.append(d.address).append('\t').append((d.name ?: "").replace('\t', ' ')).append('\n')
            }
        }
        return out.toString()
    }

    fun bleScan(ms: Int): String {
        val out = StringBuilder(fakeList("ble"))
        val a = adapter() ?: return out.toString()
        if (!mayScan() || !a.isEnabled) return out.toString()
        val scanner = a.bluetoothLeScanner ?: return out.toString()
        val seen = LinkedHashMap<String, String>()
        val cb = object : ScanCallback() {
            override fun onScanResult(callbackType: Int, result: ScanResult) {
                synchronized(seen) {
                    val name = result.scanRecord?.deviceName ?: result.device.name ?: ""
                    if (name.isNotEmpty() || !seen.containsKey(result.device.address)) seen[result.device.address] = name
                }
            }
        }
        try {
            scanner.startScan(cb)
            Thread.sleep(ms.toLong().coerceIn(500, 30000))
        } finally {
            try { scanner.stopScan(cb) } catch (e: Exception) { }
        }
        synchronized(seen) {
            for ((addr, name) in seen) out.append(addr).append('\t').append(name.replace('\t', ' ')).append('\n')
        }
        return out.toString()
    }

    fun openRfcomm(address: String): Port {
        if (fake.isNotEmpty() && address == FAKE_RFCOMM) return FakePorts.tcp(fake)
        val a = adapter() ?: throw IOException("this phone has no Bluetooth")
        if (!mayConnect()) throw IOException("Vehiclebench may not use Bluetooth yet. Tap allow Bluetooth and accept Nearby devices")
        if (!a.isEnabled) throw IOException("Bluetooth is off. Turn it on and connect again")
        val device = a.getRemoteDevice(address)
        if (mayScan()) a.cancelDiscovery()
        val socket = try {
            device.createRfcommSocketToServiceRecord(SPP).also { it.connect() }
        } catch (e: IOException) {
            try {
                device.createInsecureRfcommSocketToServiceRecord(SPP).also { it.connect() }
            } catch (e2: IOException) {
                throw IOException("the adapter did not answer on the serial port profile: ${e.message}. Check it is on, paired and not connected to another app")
            }
        }
        return StreamPort(socket.inputStream, socket.outputStream) { socket.close() }
    }

    fun openGatt(address: String, waitMs: Int): GattPort {
        if (fake.isNotEmpty() && address == FAKE_BLE) return FakePorts.gatt(fake)
        val a = adapter() ?: throw IOException("this phone has no Bluetooth")
        if (!mayConnect()) throw IOException("Vehiclebench may not use Bluetooth yet. Tap allow Bluetooth and accept Nearby devices")
        if (!a.isEnabled) throw IOException("Bluetooth is off. Turn it on and connect again")
        return Gatt.open(this, a.getRemoteDevice(address), waitMs)
    }

    fun usbDevices(): String = fakeList("usb") + Usb.list(this)

    fun askUsb(name: String) {
        val manager = getSystemService(Context.USB_SERVICE) as? UsbManager ?: return
        val device = manager.deviceList.values.firstOrNull { it.deviceName == name } ?: return
        val flags = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
        val intent = PendingIntent.getBroadcast(this, 0, Intent(USB_PERMISSION).setPackage(packageName), flags)
        runOnUiThread { manager.requestPermission(device, intent) }
    }

    fun openUsb(name: String): UsbPort {
        if (fake.isNotEmpty() && name.startsWith("fake-usb-")) return FakeUsb.open(fake, name.removePrefix("fake-usb-"))
        return Usb.open(this, name)
    }

    companion object {
        const val TAG = "vehiclebench"
        const val ASK_BLUETOOTH = 4712
        const val ASK_FILE = 4713
        const val USB_PERMISSION = "io.v0l.vehiclebench.USB_PERMISSION"
        const val FAKE_RFCOMM = "DB:00:00:00:00:01"
        const val FAKE_BLE = "DB:00:00:00:00:02"
        val SPP: UUID = UUID.fromString("00001101-0000-1000-8000-00805F9B34FB")
    }
}

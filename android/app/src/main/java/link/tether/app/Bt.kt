package link.tether.app

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import androidx.core.content.ContextCompat
import link.tether.protocol.*
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Bluetooth bonding and connecting. The caller must not be on the main thread. */
@SuppressLint("MissingPermission")
object Bt {
    fun allowed(c: Context) = Build.VERSION.SDK_INT < 31 || c.checkSelfPermission(Manifest.permission.BLUETOOTH_CONNECT) == PackageManager.PERMISSION_GRANTED
    private fun adapter(c: Context): BluetoothAdapter? = c.getSystemService(BluetoothManager::class.java)?.adapter

    /** Bonds if needed. The user confirms the code on both devices. Null on success. */
    fun bond(c: Context, address: String): String? {
        val mac = PairQr.mac(address) ?: return "The computer sent an unusable Bluetooth address."
        if (!allowed(c)) return "Allow Nearby devices in Tether Link on the phone first."
        val ad = adapter(c)?.takeIf { it.isEnabled } ?: return "Turn on Bluetooth on the phone first."
        val d = ad.getRemoteDevice(mac)
        if (d.bondState == BluetoothDevice.BOND_BONDED) return null
        val done = CountDownLatch(1)
        val watch = object : BroadcastReceiver() {
            override fun onReceive(x: Context, i: Intent) {
                @Suppress("DEPRECATION") val who = i.getParcelableExtra<BluetoothDevice>(BluetoothDevice.EXTRA_DEVICE)
                val now = i.getIntExtra(BluetoothDevice.EXTRA_BOND_STATE, 0)
                if (who?.address == mac && now != BluetoothDevice.BOND_BONDING) done.countDown()
            }
        }
        ContextCompat.registerReceiver(c, watch, IntentFilter(BluetoothDevice.ACTION_BOND_STATE_CHANGED), ContextCompat.RECEIVER_EXPORTED)
        try {
            if (d.bondState == BluetoothDevice.BOND_NONE && !d.createBond()) return "The phone could not start Bluetooth pairing."
            done.await(75, TimeUnit.SECONDS)
        } finally {
            c.unregisterReceiver(watch)
        }
        return if (d.bondState == BluetoothDevice.BOND_BONDED) null else "Bluetooth pairing was not completed. Confirm the code on both devices."
    }

    /** Computers this phone is paired with in Bluetooth settings. */
    fun computers(c: Context): List<BluetoothDevice> {
        if (!allowed(c)) return emptyList()
        return adapter(c)?.takeIf { it.isEnabled }?.bondedDevices.orEmpty().filter { it.bluetoothClass?.majorDeviceClass == android.bluetooth.BluetoothClass.Device.Major.COMPUTER }
    }
    fun name(d: BluetoothDevice): String = d.name ?: "Computer"

    /** The paired computer as a Bluetooth device, if this phone is paired with it by Bluetooth. */
    fun computer(c: Context, address: String?): BluetoothDevice? =
        address?.let { a -> computers(c).find { it.address.equals(a, true) } } ?: computers(c).singleOrNull()

    /** Opens that device's own page in Bluetooth settings where the phone allows it, else the list. True if its own page. */
    fun openDetails(c: Context, d: BluetoothDevice?): Boolean {
        if (d != null) for (i in listOf(
            // Samsung: the device's page with its Calls and Audio switches.
            Intent("com.samsung.settings.DEVICE_PROFILES_SETTINGS").putExtra("address", d.address),
            // Some other phones.
            Intent("android.settings.BLUETOOTH_DEVICE_DETAIL_SETTINGS").putExtra("device_address", d.address),
        )) {
            if (i.resolveActivity(c.packageManager) == null) continue
            try { c.startActivity(i); return true } catch (_: Exception) {}
        }
        c.startActivity(Intent(android.provider.Settings.ACTION_BLUETOOTH_SETTINGS))
        return false
    }

    /** Connects to Tether Link on a bonded computer. */
    fun dial(d: BluetoothDevice, key: DeviceKey, pin: ByteArray?): TlsStream {
        val s = d.createRfcommSocketToServiceRecord(LinkService.BT_UUID)
        val h = Handler(Looper.getMainLooper())
        // Bluetooth sockets have no timeout; closing one frees a stuck connect or handshake.
        val guard = Runnable { try { s.close() } catch (_: Exception) {} }
        h.postDelayed(guard, 20_000)
        try {
            s.connect()
            return TlsStream(s.inputStream, s.outputStream, key, pin).also { it.handshake() }
        } catch (e: Exception) {
            try { s.close() } catch (_: Exception) {}
            throw e
        } finally {
            h.removeCallbacks(guard)
        }
    }
    fun dial(c: Context, address: String, key: DeviceKey, pin: ByteArray): TlsStream =
        dial((adapter(c) ?: throw ProtocolException("This phone has no Bluetooth")).getRemoteDevice(address), key, pin)
}

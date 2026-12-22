package dev.ramload

import android.app.Activity
import android.app.PendingIntent
import android.content.Intent
import android.hardware.usb.*
import android.net.Uri
import android.os.Bundle
import android.util.Base64
import android.webkit.*

class MainActivity : Activity() {
    private var conn: UsbDeviceConnection? = null
    private var input: UsbEndpoint? = null
    private var output: UsbEndpoint? = null
    private var iface = 0
    private var picker: ValueCallback<Array<Uri>>? = null

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val web = WebView(this)
        web.fitsSystemWindows = true
        web.settings.javaScriptEnabled = true
        web.addJavascriptInterface(this, "Android")
        web.webChromeClient = object : WebChromeClient() {
            override fun onShowFileChooser(v: WebView, cb: ValueCallback<Array<Uri>>, p: FileChooserParams): Boolean {
                picker?.onReceiveValue(null)
                picker = cb
                startActivityForResult(Intent(Intent.ACTION_GET_CONTENT).setType("*/*"), 1)
                return true
            }
        }
        setContentView(web)
        web.loadUrl("file:///android_asset/index.html")
    }

    override fun onActivityResult(req: Int, res: Int, data: Intent?) {
        picker?.onReceiveValue(data?.data?.let { arrayOf(it) })
        picker = null
    }

    /** Returns "" on success, otherwise a message for the log. */
    @JavascriptInterface
    fun open(): String {
        val usb = getSystemService(USB_SERVICE) as UsbManager
        val dev = usb.deviceList.values.firstOrNull { it.vendorId == 0x8089 } ?: return "No SayoDevice found. Use a USB OTG cable."
        if (!usb.hasPermission(dev)) {
            val intent = Intent("dev.ramload.USB").setPackage(packageName)
            usb.requestPermission(dev, PendingIntent.getBroadcast(this, 0, intent, PendingIntent.FLAG_MUTABLE))
            return "Allow USB access, then tap Connect again."
        }
        conn?.close()
        val c = usb.openDevice(dev) ?: return "Could not open the device."
        for (i in 0 until dev.interfaceCount) {
            val f = dev.getInterface(i)
            if (f.interfaceClass != UsbConstants.USB_CLASS_HID || !c.claimInterface(f, true)) continue
            // Read the HID report descriptor and look for report ID 2 (0x85 0x02).
            val d = ByteArray(4096)
            val n = c.controlTransfer(0x81, 6, 0x2200, f.id, d, d.size, 1000)
            if ((0 until n - 1).any { d[it] == 0x85.toByte() && d[it + 1] == 2.toByte() }) {
                val eps = (0 until f.endpointCount).map { f.getEndpoint(it) }
                input = eps.firstOrNull { it.direction == UsbConstants.USB_DIR_IN }
                output = eps.firstOrNull { it.direction == UsbConstants.USB_DIR_OUT }
                iface = f.id
                conn = c
                return if (input != null) "" else "Interface has no input endpoint."
            }
            c.releaseInterface(f)
        }
        c.close()
        return "No interface with report 0x02."
    }

    @JavascriptInterface
    fun send(b64: String): Boolean {
        val p = Base64.decode(b64, Base64.DEFAULT)
        val c = conn ?: return false
        val out = output
        val n = if (out != null) c.bulkTransfer(out, p, p.size, 1000)
        else c.controlTransfer(0x21, 9, 0x0202, iface, p, p.size, 1000)
        return n == p.size
    }

    @JavascriptInterface
    fun read(ms: Int): String {
        val buf = ByteArray(1024)
        val n = conn?.bulkTransfer(input ?: return "", buf, buf.size, ms) ?: -1
        return if (n > 0) Base64.encodeToString(buf, 0, n, Base64.NO_WRAP) else ""
    }
}

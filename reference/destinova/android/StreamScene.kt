package com.destinovacall.app

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.BitmapFactory
import android.net.Uri
import android.view.ViewGroup
import android.webkit.WebView
import android.webkit.WebViewClient
import com.pedro.encoder.input.gl.render.filters.`object`.BaseObjectFilterRender
import com.pedro.encoder.input.gl.render.filters.`object`.ImageFilterRender
import com.pedro.encoder.input.gl.render.filters.`object`.ViewSurfaceFilterRender
import com.pedro.library.view.GlInterface
import io.flutter.plugin.common.MethodCall

/**
 * Flutter draws the static sources together. Each webcam is a viewer on a private virtual display. The screen, when the
 * scene places it (screenRect), is moved into its place first, under everything else (ScreenPlaceFilter).
 */
class StreamScene(private val context: Context, private val gl: GlInterface, private val width: Int, private val height: Int) {
    class Layers(call: MethodCall) {
        val cameras = call.argument<List<Map<String, Any>>>("cameras").orEmpty()
        val png = call.argument<ByteArray>("overlay")
        val rect = call.argument<List<Int>>("overlayRect")
        val screen = call.argument<List<Int>>("screenRect")
    }

    private val viewers = mutableListOf<WebView>()
    private var current: Layers? = null
    private var image: ImageFilterRender? = null
    private var screen: ScreenPlaceFilter? = null

    private fun BaseObjectFilterRender.place(rect: List<Int>) {
        setScale(100f * rect[2] / width, 100f * rect[3] / height)
        setPosition(100f * rect[0] / width, 100f * rect[1] / height)
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun viewer(camera: Map<String, Any>): WebView {
        // Only pass the parsed stream ID and password to the official viewer.
        val url = Uri.parse("https://vdo.ninja/?cleanoutput&noaudio&autostart").buildUpon()
            .appendQueryParameter("view", camera["view"] as String)
            .appendQueryParameter("password", (camera["password"] as String).ifEmpty { "false" })
            .build()
        return WebView(context).apply {
            webViewClient = WebViewClient()
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.mediaPlaybackRequiresUserGesture = false
            settings.allowFileAccess = false
            settings.allowContentAccess = false
            loadUrl(url.toString())
        }
    }

    fun applyScene(next: Layers) {
        val overlay = next.png?.let { bytes ->
            val bitmap = requireNotNull(BitmapFactory.decodeByteArray(bytes, 0, bytes.size))
            ImageFilterRender().apply {
                setImage(bitmap)
                place(requireNotNull(next.rect))
            }
        }
        // The screen's filter must stay first: adding or taking it away rebuilds the filters.
        if (next.cameras != current?.cameras || (next.screen != null) != (screen != null)) {
            if (current != null) gl.clearFilters()
            close()
            next.screen?.let { rect ->
                val filter = ScreenPlaceFilter().apply { place(rect, width, height) }
                gl.addFilter(filter)
                screen = filter
            }
            for (camera in next.cameras) {
                val web = viewer(camera)
                viewers.add(web)
                val rect = (camera["rect"] as List<*>).map { it as Int }
                gl.addFilter(ViewSurfaceFilterRender().apply {
                    setView(web)
                    place(rect)
                })
            }
        } else {
            next.screen?.let { screen?.place(it, width, height) }
            image?.let { gl.removeFilter(it) }
        }
        if (overlay != null) gl.addFilter(overlay)
        image = overlay
        current = next
    }

    fun close() {
        for (web in viewers) {
            (web.parent as? ViewGroup)?.removeView(web)
            web.stopLoading()
            web.destroy()
        }
        viewers.clear()
        current = null
        image = null
        screen = null
    }
}

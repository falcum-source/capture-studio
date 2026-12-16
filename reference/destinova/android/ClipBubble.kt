package com.destinovacall.app

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.RectF
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.WindowManager
import kotlin.math.abs
import kotlin.math.min

/// The floating clip button on Android: a small round button over your game while the replay buffer runs
/// (StreamService.kt). Tap it to save the replay; drag it anywhere (it snaps to the nearest side and remembers where).
/// Needs "Display over other apps" (Settings.canDrawOverlays); without it nothing is shown. It is part of the screen,
/// so it shows in the video too: it stays small and see-through until touched.
class ClipBubble(private val context: Context, private val onClip: () -> Boolean) {
    private val windows = context.getSystemService(Context.WINDOW_SERVICE) as WindowManager
    private val prefs = context.getSharedPreferences("clip_bubble", Context.MODE_PRIVATE)
    private val main = Handler(Looper.getMainLooper())
    private val density = context.resources.displayMetrics.density
    private val size = (52 * density).toInt()
    private var view: BubbleView? = null
    private var params: WindowManager.LayoutParams? = null

    val showing: Boolean get() = view != null

    @SuppressLint("ClickableViewAccessibility")
    fun show() {
        if (view != null || !allowed(context)) return
        @Suppress("DEPRECATION")
        val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY
        else WindowManager.LayoutParams.TYPE_PHONE
        val p = WindowManager.LayoutParams(
            size, size, type,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
            PixelFormat.TRANSLUCENT,
        ).apply {
            gravity = Gravity.TOP or Gravity.START
            val screen = context.resources.displayMetrics
            x = prefs.getInt("x", screen.widthPixels - size - (8 * density).toInt())
            y = prefs.getInt("y", screen.heightPixels / 3)
        }
        val v = BubbleView(context)
        v.alpha = IDLE
        v.setOnTouchListener(Dragger(p))
        try {
            windows.addView(v, p)
            view = v
            params = p
            keep(p)
        } catch (e: Exception) {
            android.util.Log.w("ClipBubble", "Couldn't show the clip button", e)
        }
    }

    fun hide() {
        val v = view ?: return
        view = null
        main.removeCallbacksAndMessages(null)
        try {
            windows.removeView(v)
        } catch (_: Exception) {
        }
    }

    /// Keeps the button on the screen (after a rotation or a smaller screen).
    private fun keep(p: WindowManager.LayoutParams) {
        val screen = context.resources.displayMetrics
        p.x = p.x.coerceIn(0, (screen.widthPixels - size).coerceAtLeast(0))
        p.y = p.y.coerceIn(0, (screen.heightPixels - size).coerceAtLeast(0))
        view?.let { windows.updateViewLayout(it, p) }
    }

    private fun clipped(ok: Boolean) {
        val v = view ?: return
        v.flash = if (ok) FLASH_OK else FLASH_NO
        v.alpha = 1f
        v.invalidate()
        main.removeCallbacksAndMessages(null)
        main.postDelayed({
            view?.let {
                it.flash = 0
                it.alpha = IDLE
                it.invalidate()
            }
        }, 900)
    }

    private inner class Dragger(private val p: WindowManager.LayoutParams) : View.OnTouchListener {
        private val slop = ViewConfiguration.get(context).scaledTouchSlop
        private var downX = 0f
        private var downY = 0f
        private var startX = 0
        private var startY = 0
        private var moved = false

        @SuppressLint("ClickableViewAccessibility")
        override fun onTouch(v: View, e: MotionEvent): Boolean {
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    downX = e.rawX
                    downY = e.rawY
                    startX = p.x
                    startY = p.y
                    moved = false
                    v.alpha = 1f
                }
                MotionEvent.ACTION_MOVE -> {
                    val dx = e.rawX - downX
                    val dy = e.rawY - downY
                    if (!moved && (abs(dx) > slop || abs(dy) > slop)) moved = true
                    if (moved) {
                        p.x = startX + dx.toInt()
                        p.y = startY + dy.toInt()
                        keep(p)
                    }
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    if (moved) {
                        // Snap to the nearer side, out of the way of the game.
                        val width = context.resources.displayMetrics.widthPixels
                        val edge = (4 * density).toInt()
                        p.x = if (p.x + size / 2 < width / 2) edge else width - size - edge
                        keep(p)
                        prefs.edit().putInt("x", p.x).putInt("y", p.y).apply()
                        v.alpha = IDLE
                    } else if (e.actionMasked == MotionEvent.ACTION_UP) {
                        v.performHapticFeedback(android.view.HapticFeedbackConstants.VIRTUAL_KEY)
                        clipped(onClip())
                    } else {
                        v.alpha = IDLE
                    }
                }
            }
            return true
        }
    }

    /// A dark circle with a white "replay" arrow and a red dot; green when a clip was saved, red when not ready.
    private class BubbleView(context: Context) : View(context) {
        var flash = 0
        private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
        private val ring = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            color = Color.argb(90, 255, 255, 255)
        }
        private val line = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            color = Color.WHITE
            strokeCap = Paint.Cap.ROUND
        }
        private val head = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.WHITE }
        private val dot = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.rgb(239, 68, 68) }

        init {
            contentDescription = "Save replay"
        }

        override fun onDraw(canvas: Canvas) {
            val s = min(width, height).toFloat()
            val c = s / 2
            fill.color = when (flash) {
                FLASH_OK -> Color.rgb(22, 163, 74)
                FLASH_NO -> Color.rgb(185, 28, 28)
                else -> Color.argb(200, 20, 20, 28)
            }
            canvas.drawCircle(c, c, c - 1, fill)
            ring.strokeWidth = s * 0.03f
            canvas.drawCircle(c, c, c - ring.strokeWidth, ring)
            // A circular arrow turning back (replay): it runs left, down, right and up, its head at the top right
            // pointing up and left.
            val r = s * 0.22f
            line.strokeWidth = s * 0.07f
            canvas.drawArc(RectF(c - r, c - r, c + r, c + r), -60f, 300f, false, line)
            val px = c + r * 0.5f
            val py = c - r * 0.866f
            val dx = -0.866f
            val dy = -0.5f
            val h = s * 0.13f
            canvas.drawPath(Path().apply {
                moveTo(px + dx * h, py + dy * h)
                lineTo(px - dy * h * 0.75f - dx * h * 0.3f, py + dx * h * 0.75f - dy * h * 0.3f)
                lineTo(px + dy * h * 0.75f - dx * h * 0.3f, py - dx * h * 0.75f - dy * h * 0.3f)
                close()
            }, head)
            if (flash == 0) canvas.drawCircle(c, c, s * 0.07f, dot)
        }
    }

    companion object {
        private const val IDLE = 0.55f
        private const val FLASH_OK = 1
        private const val FLASH_NO = 2

        fun allowed(context: Context) = Build.VERSION.SDK_INT < Build.VERSION_CODES.M || Settings.canDrawOverlays(context)
    }
}

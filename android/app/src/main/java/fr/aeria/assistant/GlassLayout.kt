package fr.aeria.assistant

import android.content.Context
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Outline
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RadialGradient
import android.graphics.RectF
import android.graphics.Shader
import android.util.AttributeSet
import android.view.View
import android.view.ViewOutlineProvider
import android.widget.LinearLayout
import fr.aeria.assistant.AeriaStyle.fade
import fr.aeria.assistant.AeriaStyle.swing

/**
 * Le verre d'Aeria (`glass_shell` du dock) : fond `fill`, trois halos colorés qui
 * dérivent lentement (accent, second accent, rose), reflet sur le bord haut, liseré.
 */
class GlassLayout @JvmOverloads constructor(ctx: Context, attrs: AttributeSet? = null) : LinearLayout(ctx, attrs) {

    private val dp = resources.displayMetrics.density
    private val radius = resources.getDimension(R.dimen.aeria_radius_shell)
    private val blob = resources.getFloat(R.dimen.aeria_blob)
    private val accent = AeriaStyle.accent(ctx)
    private val accent2 = AeriaStyle.accent2(ctx)
    private val pink = ctx.getColor(R.color.aeria_halo_pink)
    private val hi = ctx.getColor(R.color.aeria_stroke_hi)

    private val fill = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = ctx.getColor(R.color.aeria_fill) }
    private val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = dp
        color = ctx.getColor(R.color.aeria_stroke)
    }
    private val halo = Paint(Paint.ANTI_ALIAS_FLAG)
    private val line = Paint(Paint.ANTI_ALIAS_FLAG)
    private val shape = Path()
    private val edge = Path()

    init {
        setWillNotDraw(false)
        outlineProvider = object : ViewOutlineProvider() {
            override fun getOutline(view: View, outline: Outline) =
                outline.setRoundRect(0, 0, view.width, view.height, radius)
        }
        clipToOutline = true
    }

    override fun onSizeChanged(w: Int, h: Int, ow: Int, oh: Int) {
        super.onSizeChanged(w, h, ow, oh)
        shape.reset()
        shape.addRoundRect(RectF(0f, 0f, w.toFloat(), h.toFloat()), radius, radius, Path.Direction.CW)
        edge.reset()
        val i = dp / 2
        edge.addRoundRect(RectF(i, i, w - i, h - i), radius - i, radius - i, Path.Direction.CW)
        val m = 14 * dp
        line.shader = LinearGradient(m, 0f, w - m, 0f, intArrayOf(fade(hi, 0f), hi, fade(hi, 0f)), null, Shader.TileMode.CLAMP)
    }

    override fun onDraw(c: Canvas) {
        val w = width.toFloat()
        val h = height.toFloat()
        c.drawPath(shape, fill)

        // Mêmes halos que le dock, mis à l'échelle d'un panneau plus étroit.
        val k = (w / (716 * dp)).coerceIn(0.7f, 1f)
        val halos = arrayOf(
            floatArrayOf(80 * dp, -30 * dp, 140 * dp, 40 * dp, 0.2f, swing(22_000.0), blob),
            floatArrayOf(w - 100 * dp, -10 * dp, -160 * dp, 30 * dp, -0.1f, swing(26_000.0), blob),
            floatArrayOf(w * 0.65f, h, -200 * dp, -60 * dp, 0.25f, swing(30_000.0), blob * 0.6f),
        )
        val colors = intArrayOf(accent, accent2, pink)
        c.save()
        c.clipPath(shape)
        for ((n, v) in halos.withIndex()) {
            val (cx, cy, dx, dy, grow, p, op) = v
            val r = 210 * dp * k * (1 + grow * p)
            val col = colors[n]
            halo.shader = RadialGradient(
                cx + dx * k * p, cy + dy * k * p, r,
                intArrayOf(fade(col, op), fade(col, op * 0.45f), fade(col, 0f)),
                floatArrayOf(0f, 0.45f, 1f), Shader.TileMode.CLAMP,
            )
            c.drawRect(0f, 0f, w, h, halo)
        }
        c.restore()

        c.drawRect(14 * dp, 0f, w - 14 * dp, dp, line)
        c.drawPath(edge, stroke)

        // 20 images par seconde suffisent à des halos qui bougent en 22 à 30 s.
        if (AeriaStyle.animated() && isAttachedToWindow) postInvalidateDelayed(50)
    }

    private operator fun FloatArray.component6() = this[5]
    private operator fun FloatArray.component7() = this[6]
}

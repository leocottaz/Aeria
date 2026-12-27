package fr.aeria.assistant

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RadialGradient
import android.graphics.Shader
import android.view.View
import fr.aeria.assistant.AeriaStyle.fade
import fr.aeria.assistant.AeriaStyle.swing

/** Fond de l'appli : le verre du dock en plein écran, avec ses trois halos qui dérivent. Les cartes se posent dessus. */
class Backdrop(c: Context) : View(c) {
    private val dp = resources.displayMetrics.density
    private val fill = AeriaStyle.solid(c)
    private val blob = resources.getFloat(R.dimen.aeria_blob)
    private val colors = intArrayOf(AeriaStyle.accent(c), AeriaStyle.accent2(c), c.getColor(R.color.aeria_halo_pink))
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private var halos = emptyList<RadialGradient>()

    override fun onSizeChanged(w: Int, h: Int, ow: Int, oh: Int) {
        // Un dégradé par halo, déplacé ensuite : rien à recréer à chaque image.
        halos = colors.mapIndexed { i, col ->
            val op = if (i == 2) blob * 0.55f else blob
            RadialGradient(0f, 0f, w * 0.85f, intArrayOf(fade(col, op), fade(col, op * 0.45f), fade(col, 0f)), floatArrayOf(0f, 0.45f, 1f), Shader.TileMode.CLAMP)
        }
    }

    override fun onDraw(c: Canvas) {
        c.drawColor(fill)
        val w = width.toFloat()
        val h = height.toFloat()
        val a = swing(22_000.0); val b = swing(26_000.0); val d = swing(30_000.0)
        halo(c, 0, w * 0.08f + 90 * dp * a, -20 * dp + 40 * dp * a, 1 + 0.15f * a)
        halo(c, 1, w * 0.98f - 90 * dp * b, 40 * dp * b, 1 - 0.1f * b)
        halo(c, 2, w * 0.65f - 120 * dp * d, h * 0.97f - 50 * dp * d, 1 + 0.2f * d)
        // Ils bougent en 22 à 30 s : dix images par seconde suffisent.
        if (AeriaStyle.animated() && isAttachedToWindow) postInvalidateDelayed(100)
    }

    private fun halo(c: Canvas, i: Int, x: Float, y: Float, k: Float) {
        paint.shader = halos.getOrNull(i) ?: return
        val r = width * 0.85f
        c.save()
        c.translate(x, y)
        c.scale(k, k)
        c.drawRect(-r, -r, r, r, paint)
        c.restore()
    }
}

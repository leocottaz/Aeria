package fr.aeria.assistant

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RadialGradient
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.SweepGradient
import android.util.AttributeSet
import android.view.View
import fr.aeria.assistant.AeriaStyle.easeInOut
import fr.aeria.assistant.AeriaStyle.fade
import fr.aeria.assistant.AeriaStyle.phase

/** L'orbe d'Aeria (`orb_body` du dock) : forme qui ondule, dégradé conique qui tourne, reflet. */
class OrbView @JvmOverloads constructor(ctx: Context, attrs: AttributeSet? = null) : View(ctx, attrs) {

    private val morph = resources.getIntArray(R.array.aeria_orb_morph).map { it.toFloat() }
    private val morphMs = resources.getInteger(R.integer.aeria_orb_morph_ms).toDouble()
    private val spinMs = resources.getInteger(R.integer.aeria_orb_spin_ms).toDouble()
    private val a = AeriaStyle.accent(ctx)
    private val b = AeriaStyle.accent2(ctx)
    private val pink = ctx.getColor(R.color.aeria_halo_pink)

    private val glow = Paint(Paint.ANTI_ALIAS_FLAG)
    private val body = Paint(Paint.ANTI_ALIAS_FLAG)
    private val shine = Paint(Paint.ANTI_ALIAS_FLAG)
    private val rim = Paint(Paint.ANTI_ALIAS_FLAG)
    private val path = Path()
    private val oval = RectF()

    /** La lueur déborde de l'orbe : l'orbe occupe le centre de la vue, la lueur le reste. */
    private val core = 0.64f

    override fun onSizeChanged(w: Int, h: Int, ow: Int, oh: Int) {
        val (cx, cy) = w / 2f to h / 2f
        glow.shader = RadialGradient(cx, cy, w / 2f, intArrayOf(fade(a, 0.5f), fade(a, 0.5f), fade(a, 0f)), floatArrayOf(0f, core * 0.85f, 1f), Shader.TileMode.CLAMP)
        // Le reste se dessine dans le carré de l'orbe, ramené à l'origine.
        val s = w * core
        body.shader = SweepGradient(s / 2, s / 2, intArrayOf(a, b, pink, a), null)
        rim.shader = RadialGradient(s / 2, s / 2, s / 2, intArrayOf(fade(Color.WHITE, 0f), fade(Color.WHITE, 0.45f)), floatArrayOf(0.7f, 1f), Shader.TileMode.CLAMP)
        shine.shader = LinearGradient(0f, s * 0.1f, 0f, s * 0.44f, fade(Color.WHITE, 0.75f), fade(Color.WHITE, 0f), Shader.TileMode.CLAMP)
    }

    override fun onDraw(c: Canvas) {
        c.drawCircle(width / 2f, height / 2f, width / 2f, glow)
        val w = width * core
        val h = height * core
        c.save()
        c.translate((width - w) / 2, (height - h) / 2)
        // Interpole entre les trois formes, comme `@keyframes morph`.
        val p = phase(morphMs)
        val (i, q) = when {
            p < 0.33f -> 0 to p / 0.33f
            p < 0.66f -> 1 to (p - 0.33f) / 0.33f
            else -> 2 to (p - 0.66f) / 0.34f
        }
        val e = easeInOut(q)
        val k = FloatArray(8) { n -> morph[i * 8 + n] + (morph[(i + 1) % 3 * 8 + n] - morph[i * 8 + n]) * e }
        blob(w, h, k)

        c.save()
        c.clipPath(path)
        c.save()
        c.rotate(phase(spinMs) * 360, w / 2, h / 2)
        c.drawCircle(w / 2, h / 2, w, body)
        c.restore()
        oval.set(w * 0.18f, h * 0.1f, w * 0.70f, h * 0.44f)
        c.drawOval(oval, shine)
        c.drawRect(0f, 0f, w, h, rim)
        c.restore()
        c.restore()

        if (AeriaStyle.animated() && isAttachedToWindow) postInvalidateDelayed(50)
    }

    /** `border-radius` en % : 4 rayons horizontaux puis 4 verticaux. */
    private fun blob(w: Float, h: Float, k: FloatArray) {
        val rx = FloatArray(4) { k[it] * w / 100 }
        val ry = FloatArray(4) { k[it + 4] * h / 100 }
        path.reset()
        path.moveTo(rx[0], 0f)
        path.lineTo(w - rx[1], 0f)
        oval.set(w - 2 * rx[1], 0f, w, 2 * ry[1]); path.arcTo(oval, -90f, 90f)
        path.lineTo(w, h - ry[2])
        oval.set(w - 2 * rx[2], h - 2 * ry[2], w, h); path.arcTo(oval, 0f, 90f)
        path.lineTo(rx[3], h)
        oval.set(0f, h - 2 * ry[3], 2 * rx[3], h); path.arcTo(oval, 90f, 90f)
        path.lineTo(0f, ry[0])
        oval.set(0f, 0f, 2 * rx[0], 2 * ry[0]); path.arcTo(oval, 180f, 90f)
        path.close()
    }
}

package fr.aeria.assistant

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.RadialGradient
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.drawable.Drawable
import android.graphics.drawable.LayerDrawable

/** Les huit fonds de note du dock : deux halos, en haut à gauche et en bas à droite. */
object NoteThemes {
    class Theme(val id: String, val name: String, val a: Int, val b: Int, val op: Float)

    val ALL = listOf(
        Theme("verre", "Verre", 0x9a9ab0, 0x6c6c86, 0.0f),
        Theme("aurore", "Aurore", 0x8b7cff, 0x3fd0e0, 0.44f),
        Theme("ocean", "Océan", 0x2f7cff, 0x19c3a6, 0.44f),
        Theme("crepuscule", "Crépuscule", 0xff8a4c, 0xc44dff, 0.42f),
        Theme("rose", "Rose", 0xff6fb1, 0xffb07a, 0.42f),
        Theme("ambre", "Ambre", 0xffb547, 0xff6b5e, 0.40f),
        Theme("foret", "Forêt", 0x3ddc84, 0x1fb5a8, 0.40f),
        Theme("nuit", "Nuit", 0x5b4bd6, 0x0f7fb8, 0.56f),
    )

    fun of(id: String) = ALL.firstOrNull { it.id == id } ?: ALL[0]

    private fun argb(rgb: Int, op: Float) = Color.argb((op * 255).toInt().coerceIn(0, 255), Color.red(rgb), Color.green(rgb), Color.blue(rgb))

    /** Halos seuls, coins arrondis de `radius` pixels. */
    class Halos(private val t: Theme, private val radius: Float, private val k: Float = 1f, private val reach: Float = 1.1f) : Drawable() {
        private val p = Paint(Paint.ANTI_ALIAS_FLAG)
        private val shape = Path()
        private var one: Shader? = null
        private var two: Shader? = null

        override fun onBoundsChange(b: Rect) {
            shape.reset()
            shape.addRoundRect(RectF(b), radius, radius, Path.Direction.CW)
            val r = maxOf(1f, b.width() * reach)
            one = RadialGradient(b.left.toFloat(), b.top.toFloat(), r, argb(t.a, t.op * k), argb(t.a, 0f), Shader.TileMode.CLAMP)
            two = RadialGradient(b.right.toFloat(), b.bottom.toFloat(), r, argb(t.b, t.op * k), argb(t.b, 0f), Shader.TileMode.CLAMP)
        }

        override fun draw(c: Canvas) {
            if (t.op == 0f) return
            p.shader = one; c.drawPath(shape, p)
            p.shader = two; c.drawPath(shape, p)
        }

        override fun setAlpha(a: Int) {}
        override fun setColorFilter(f: ColorFilter?) {}
        @Deprecated("Deprecated in Java")
        override fun getOpacity() = PixelFormat.TRANSLUCENT
    }

    /** Fond d'une carte de note dans la grille. */
    fun card(c: Context, id: String): Drawable = LayerDrawable(arrayOf(AeriaStyle.glass(c), Halos(of(id), Ui.dp(c, 18f).toFloat(), 0.8f)))
}

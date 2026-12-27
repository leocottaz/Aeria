package fr.aeria.assistant

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.LayerDrawable
import android.graphics.drawable.ShapeDrawable
import android.graphics.drawable.StateListDrawable
import android.graphics.drawable.shapes.PathShape
import android.os.SystemClock
import android.widget.TextView
import kotlin.math.PI
import kotlin.math.cos

/**
 * Le style d'Aeria côté Android. Les valeurs viennent des ressources `aeria_*`,
 * produites par `src/ui/tokens.rs` : ce fichier ne fait que les assembler
 * comme le dock les dessine (mêmes mélanges, mêmes dégradés).
 */
object AeriaStyle {

    // --- couleurs, comme `Color::fade` et `Color::mix` du dock ---

    fun fade(c: Int, p: Float): Int =
        Color.argb((Color.alpha(c) * p).toInt().coerceIn(0, 255), Color.red(c), Color.green(c), Color.blue(c))

    /** `a.mix(p, b)` : p de a, le reste de b (couleurs opaques). */
    fun mix(a: Int, p: Float, b: Int): Int {
        val q = 1 - p
        return Color.rgb(
            (Color.red(a) * p + Color.red(b) * q).toInt(),
            (Color.green(a) * p + Color.green(b) * q).toInt(),
            (Color.blue(a) * p + Color.blue(b) * q).toInt(),
        )
    }

    /** Accent choisi sur le PC (réglage synchronisé), sinon celui par défaut. */
    fun accent(c: Context) = accentColor(c, "aeria_accent", R.color.aeria_accent)
    fun accent2(c: Context) = accentColor(c, "aeria_accent2", R.color.aeria_accent2)

    private fun accentColor(c: Context, base: String, default: Int): Int {
        val name = AeriaSync.setting(c, "accent")
        val id = if (name.isEmpty()) 0 else c.resources.getIdentifier("${base}_$name", "color", c.packageName)
        return c.getColor(if (id != 0) id else default)
    }

    // --- animations : `swing` et `Ease::InOut` du dock ---

    private val start = SystemClock.uptimeMillis()

    fun animated() = ValueAnimator.areAnimatorsEnabled()

    fun easeInOut(t: Float) = (0.5 - 0.5 * cos(PI * t)).toFloat()

    /** Va-et-vient de 0 à 1 puis de 1 à 0, `ms` dans chaque sens. */
    fun swing(ms: Double): Float {
        if (!animated()) return 0f
        var p = (((SystemClock.uptimeMillis() - start) % (ms * 2)) / (ms * 2) * 2).toFloat()
        if (p > 1) p = 2 - p
        return easeInOut(p)
    }

    /** Avancement de 0 à 1 dans un cycle de `ms`. */
    fun phase(ms: Double): Float =
        if (!animated()) 0f else (((SystemClock.uptimeMillis() - start) % ms) / ms).toFloat()

    // --- éléments ---

    /** Rectangle arrondi coin par coin : haut gauche, haut droit, bas droit, bas gauche. */
    fun corners(w: Float, h: Float, r: FloatArray): Path = Path().apply {
        addRoundRect(RectF(0f, 0f, w, h), floatArrayOf(r[0], r[0], r[1], r[1], r[2], r[2], r[3], r[3]), Path.Direction.CW)
    }

    /** Champ de saisie (`field_box`) : fond `field`, liseré `stroke`, accent quand il a le focus. */
    fun field(c: Context): Drawable {
        val r = c.resources.getDimension(R.dimen.aeria_radius_field)
        val dp = c.resources.displayMetrics.density
        fun box(border: Int) = GradientDrawable().apply {
            cornerRadius = r
            setColor(c.getColor(R.color.aeria_field))
            setStroke(dp.toInt().coerceAtLeast(1), border)
        }
        return StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_focused), box(fade(accent(c), 0.65f)))
            addState(intArrayOf(), box(c.getColor(R.color.aeria_stroke)))
        }
    }

    /** Bouton principal : dégradé de l'accent, éclairci en haut, reflet blanc sur le bord haut. */
    fun primaryButton(c: Context): Drawable {
        val r = c.resources.getDimension(R.dimen.aeria_radius_field)
        val a = accent(c)
        val body = GradientDrawable(GradientDrawable.Orientation.TOP_BOTTOM, intArrayOf(mix(a, 0.88f, Color.WHITE), a)).apply {
            cornerRadius = r
        }
        val shine = GradientDrawable().apply {
            cornerRadius = r
            setColor(Color.TRANSPARENT)
            setStroke(1, fade(Color.WHITE, 0.35f))
        }
        return LayerDrawable(arrayOf(body, shine)).also { it.setLayerInset(1, 0, 0, 0, -1) }
    }

    /** Bouton discret : fond `hover`, liseré `stroke`. */
    fun quietButton(c: Context): Drawable = GradientDrawable().apply {
        cornerRadius = c.resources.getDimension(R.dimen.aeria_radius_field)
        setColor(c.getColor(R.color.aeria_hover))
        setStroke(1, c.getColor(R.color.aeria_stroke))
    }

    /** Bulle de l'utilisateur : coin bas droit pincé, accent éclairci en haut et assombri en bas. */
    fun userBubble(c: Context): Drawable {
        val res = c.resources
        val r = res.getDimension(R.dimen.aeria_radius_bubble)
        val tail = res.getDimension(R.dimen.aeria_radius_bubble_tail)
        val a = accent(c)
        val top = mix(a, 0.88f, Color.WHITE)
        val bottom = mix(a, 0.88f, Color.BLACK)
        return object : ShapeDrawable() {
            override fun onBoundsChange(b: android.graphics.Rect) {
                super.onBoundsChange(b)
                shape = PathShape(corners(b.width().toFloat(), b.height().toFloat(), floatArrayOf(r, r, tail, r)), b.width().toFloat(), b.height().toFloat())
                paint.shader = LinearGradient(0f, 0f, 0f, b.height().toFloat(), top, bottom, Shader.TileMode.CLAMP)
            }
        }
    }

    /** Titre de vue (`TITLE_STYLE`). */
    fun title(t: TextView) {
        val res = t.resources
        t.setTextSize(android.util.TypedValue.COMPLEX_UNIT_PX, res.getDimension(R.dimen.aeria_text_title))
        t.letterSpacing = res.getFloat(R.dimen.aeria_spacing_title)
        t.typeface = android.graphics.Typeface.create(null, res.getInteger(R.integer.aeria_weight_title), false)
        t.setTextColor(t.context.getColor(R.color.aeria_fg))
    }

    fun transparent() = ColorDrawable(Color.TRANSPARENT)

    private fun px(c: Context, v: Float) = v * c.resources.displayMetrics.density

    /** Forme arrondie unie, liseré facultatif. */
    fun round(c: Context, fill: Int, radiusDp: Float, stroke: Int? = null): Drawable = GradientDrawable().apply {
        cornerRadius = px(c, radiusDp)
        setColor(fill)
        if (stroke != null) setStroke(px(c, 1f).toInt().coerceAtLeast(1), stroke)
    }

    fun circle(fill: Int, stroke: Int? = null, strokePx: Int = 2): Drawable = GradientDrawable().apply {
        shape = GradientDrawable.OVAL
        setColor(fill)
        if (stroke != null) setStroke(strokePx, stroke)
    }

    /** Bouton rond d'envoi : dégradé de l'accent. */
    fun sendButton(c: Context): Drawable {
        val a = accent(c)
        return GradientDrawable(GradientDrawable.Orientation.TL_BR, intArrayOf(mix(a, 0.8f, Color.WHITE), a)).apply {
            shape = GradientDrawable.OVAL
        }
    }

    /** Couleurs de sens, communes aux écrans. */
    const val GOLD = 0xFFFFB938.toInt()
    const val RED = 0xFFFF6B7D.toInt()
    const val GREEN = 0xFF34C77B.toInt()

    fun dark(c: Context) = c.resources.configuration.uiMode and android.content.res.Configuration.UI_MODE_NIGHT_MASK ==
        android.content.res.Configuration.UI_MODE_NIGHT_YES

    /** Fond uni du thème, sans transparence. */
    fun solid(c: Context) = c.getColor(R.color.aeria_fill) or 0xFF000000.toInt()

    /** Carte de verre posée sur le fond (`Ui::card` du dock) ; `tint` : teinte qui part de la gauche. */
    fun glass(c: Context, radiusDp: Float = 18f, tint: Int? = null): Drawable = GradientDrawable(
        if (tint == null) GradientDrawable.Orientation.TOP_BOTTOM else GradientDrawable.Orientation.LEFT_RIGHT,
        intArrayOf(tint ?: c.getColor(R.color.aeria_glass_a), c.getColor(R.color.aeria_glass_b)),
    ).apply {
        cornerRadius = px(c, radiusDp)
        setStroke(px(c, 1f).toInt().coerceAtLeast(1), if (tint == null) c.getColor(R.color.aeria_stroke) else fade(tint or 0xFF000000.toInt(), 0.45f))
    }

    /** Bulle d'Aeria : verre discret, coin bas gauche pincé. */
    fun botBubble(c: Context): Drawable {
        val r = c.resources.getDimension(R.dimen.aeria_radius_bubble)
        val tail = c.resources.getDimension(R.dimen.aeria_radius_bubble_tail)
        return GradientDrawable().apply {
            cornerRadii = floatArrayOf(r, r, r, r, r, r, tail, tail)
            setColor(c.getColor(R.color.aeria_glass_a))
            setStroke(1, c.getColor(R.color.aeria_stroke))
        }
    }
}

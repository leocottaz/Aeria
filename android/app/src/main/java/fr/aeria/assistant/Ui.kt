package fr.aeria.assistant

import android.app.DatePickerDialog
import android.app.TimePickerDialog
import android.content.Context
import android.graphics.Typeface
import android.text.InputType
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Locale

/** Petites briques d'interface aux couleurs d'Aeria (les écrans sont construits en code). */
object Ui {
    fun dp(c: Context, v: Float) = (v * c.resources.displayMetrics.density).toInt()

    const val MATCH = ViewGroup.LayoutParams.MATCH_PARENT
    const val WRAP = ViewGroup.LayoutParams.WRAP_CONTENT

    fun params(c: Context, w: Int = MATCH, h: Int = WRAP, top: Float = 0f, weight: Float = 0f) =
        LinearLayout.LayoutParams(w, h, weight).apply { topMargin = dp(c, top) }

    /** Texte : `level` 0 = corps, 1 = secondaire, 2 = discret. */
    fun text(c: Context, s: CharSequence, size: Float = 14f, level: Int = 0, bold: Boolean = false) = TextView(c).apply {
        text = s
        setTextSize(TypedValue.COMPLEX_UNIT_SP, size)
        setTextColor(c.getColor(when (level) { 0 -> R.color.aeria_fg; 1 -> R.color.aeria_fg2; else -> R.color.aeria_fg3 }))
        if (bold) typeface = Typeface.create(null, 600, false)
        setLineSpacing(dp(c, 2f).toFloat(), 1f)
    }

    fun heading(c: Context, s: String) = text(c, s, 17f, bold = true)

    /** Carte de verre, comme les sections du dock. */
    fun card(c: Context, top: Float = 14f) = GlassLayout(c).apply {
        orientation = LinearLayout.VERTICAL
        val p = dp(c, 16f)
        setPadding(p, p, p, p)
        layoutParams = params(c, top = top)
    }

    fun button(c: Context, label: String, primary: Boolean = false, onClick: () -> Unit) = Button(c).apply {
        text = label
        isAllCaps = false
        stateListAnimator = null
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
        setTextColor(if (primary) 0xFFFFFFFF.toInt() else c.getColor(R.color.aeria_fg))
        background = if (primary) AeriaStyle.primaryButton(c) else AeriaStyle.quietButton(c)
        minHeight = dp(c, 42f)
        minimumHeight = dp(c, 42f)
        setPadding(dp(c, 16f), 0, dp(c, 16f), 0)
        setOnClickListener { onClick() }
    }

    fun field(c: Context, hint: String, type: Int = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES) = EditText(c).apply {
        this.hint = hint
        inputType = type
        background = AeriaStyle.field(c)
        setTextColor(c.getColor(R.color.aeria_fg))
        setHintTextColor(c.getColor(R.color.aeria_fg3))
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
        setPadding(dp(c, 12f), dp(c, 10f), dp(c, 12f), dp(c, 10f))
        minHeight = dp(c, 46f)
        isSingleLine = type and InputType.TYPE_TEXT_FLAG_MULTI_LINE == 0
        // Android met les mots de passe en chasse fixe : on garde la police d'Aeria.
        typeface = Typeface.DEFAULT
    }

    fun row(c: Context, vararg v: View, top: Float = 10f) = LinearLayout(c).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        layoutParams = params(c, top = top)
        v.forEachIndexed { i, x ->
            if (x.layoutParams == null) x.layoutParams = LinearLayout.LayoutParams(WRAP, WRAP)
            if (i > 0) (x.layoutParams as LinearLayout.LayoutParams).marginStart = dp(c, 8f)
            addView(x)
        }
    }

    /** Boutons de même largeur sur toute la ligne. */
    fun even(c: Context, top: Float, vararg v: View) = row(c, *v, top = top).apply {
        for (x in v) (x.layoutParams as LinearLayout.LayoutParams).apply { width = 0; weight = 1f }
    }

    /** Feuille en bas de l'écran, sur un fond assombri ; un appui à côté appelle `close`. */
    fun sheet(c: Context, card: View, close: () -> Unit): View {
        card.isClickable = true // un appui dessus ne ferme pas
        // Le verre laisse voir ce qu'il y a derrière : ici, cela gênerait la lecture.
        card.setBackgroundColor(c.getColor(R.color.aeria_fill) or 0xFF000000.toInt())
        // Le cadre garde les marges : `fitsSystemWindows` remplace celles de la vue qui le porte.
        val frame = FrameLayout(c).apply {
            val p = dp(c, 12f)
            setPadding(p, p, p, p)
            addView(card, FrameLayout.LayoutParams(MATCH, WRAP))
        }
        val root = FrameLayout(c).apply {
            fitsSystemWindows = true
            setBackgroundColor(AeriaStyle.fade(0xFF000000.toInt(), 0.5f))
            setOnClickListener { close() }
            addView(frame, FrameLayout.LayoutParams(MATCH, WRAP, Gravity.BOTTOM))
        }
        if (AeriaStyle.animated()) {
            root.alpha = 0f
            root.animate().alpha(1f).setDuration(160).start()
            card.translationY = dp(c, 120f).toFloat()
            card.animate().translationY(0f).setDuration(280).setInterpolator(android.view.animation.DecelerateInterpolator(2f)).start()
        }
        return root
    }

    /** Ligne d'une liste : marque à gauche, texte et sous-titre, appui et appui long. */
    fun item(c: Context, mark: String, title: String, sub: String?, muted: Boolean, strike: Boolean = false,
             onTap: () -> Unit, onLong: (() -> Unit)? = null): View = LinearLayout(c).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        setPadding(0, dp(c, 12f), 0, dp(c, 12f))
        background = AeriaStyle.transparent()
        isClickable = true
        val accent = AeriaStyle.accent(c)
        val m = when (mark) {
            // Case à cocher ronde, comme le dock.
            "○" -> View(c).apply { background = AeriaStyle.circle(0, AeriaStyle.fade(accent, 0.75f), dp(c, 1.8f)) }
            "●" -> text(c, "✓", 12f, bold = true).apply {
                gravity = Gravity.CENTER
                setTextColor(0xFFFFFFFF.toInt())
                background = AeriaStyle.circle(AeriaStyle.fade(accent, 0.55f))
            }
            "★" -> text(c, "★", 15f).apply {
                gravity = Gravity.CENTER
                setTextColor(accent)
                background = AeriaStyle.circle(0, accent, dp(c, 1.8f))
            }
            else -> text(c, mark, 15f, bold = true).apply {
                gravity = Gravity.CENTER
                setTextColor(if (muted) c.getColor(R.color.aeria_fg3) else accent)
                background = AeriaStyle.circle(AeriaStyle.fade(accent, 0.14f))
            }
        }
        addView(m, LinearLayout.LayoutParams(dp(c, 24f), dp(c, 24f)).apply { marginEnd = dp(c, 14f) })
        val col = LinearLayout(c).apply { orientation = LinearLayout.VERTICAL }
        col.addView(text(c, title, 15f, if (muted) 2 else 0).apply {
            if (strike) paintFlags = paintFlags or android.graphics.Paint.STRIKE_THRU_TEXT_FLAG
        })
        if (!sub.isNullOrEmpty()) col.addView(text(c, sub, 12.5f, 2))
        addView(col, LinearLayout.LayoutParams(0, WRAP, 1f))
        setOnClickListener { onTap() }
        onLong?.let { f -> setOnLongClickListener { f(); true } }
    }

    /** Date puis heure, choisies dans les fenêtres du système. */
    fun pickTime(c: Context, start: Long, done: (Long) -> Unit) {
        val t = Calendar.getInstance().apply { timeInMillis = start }
        DatePickerDialog(c, { _, y, m, d ->
            t.set(y, m, d)
            TimePickerDialog(c, { _, h, min ->
                t.set(Calendar.HOUR_OF_DAY, h); t.set(Calendar.MINUTE, min); t.set(Calendar.SECOND, 0); t.set(Calendar.MILLISECOND, 0)
                done(t.timeInMillis)
            }, t.get(Calendar.HOUR_OF_DAY), t.get(Calendar.MINUTE), true).show()
        }, t.get(Calendar.YEAR), t.get(Calendar.MONTH), t.get(Calendar.DAY_OF_MONTH)).apply {
            datePicker.minDate = System.currentTimeMillis() - 1000
        }.show()
    }

    /** « Aujourd'hui · 14:00 », « Demain · 9:30 », « lun. 22 déc. · 8:00 ». */
    fun whenText(ms: Long): String {
        val now = Calendar.getInstance()
        val t = Calendar.getInstance().apply { timeInMillis = ms }
        val hour = SimpleDateFormat("H:mm", Locale.FRENCH).format(t.time)
        val days = dayIndex(t) - dayIndex(now)
        val day = when (days) {
            0 -> "Aujourd'hui"
            1 -> "Demain"
            -1 -> "Hier"
            else -> SimpleDateFormat(if (t.get(Calendar.YEAR) == now.get(Calendar.YEAR)) "EEE d MMM" else "d MMM yyyy", Locale.FRENCH).format(t.time)
        }
        return "$day · $hour"
    }

    private fun dayIndex(c: Calendar) = c.get(Calendar.YEAR) * 400 + c.get(Calendar.DAY_OF_YEAR)
}

package fr.aeria.assistant

import android.animation.AnimatorSet
import android.animation.ObjectAnimator
import android.animation.StateListAnimator
import android.app.Activity
import android.app.DatePickerDialog
import android.app.TimePickerDialog
import android.content.Context
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.text.InputType
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsetsController
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.ImageView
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

    /** Carte de verre posée sur le fond, comme les sections du dock. */
    fun card(c: Context, top: Float = 12f) = LinearLayout(c).apply {
        orientation = LinearLayout.VERTICAL
        val p = dp(c, 16f)
        setPadding(p, p, p, p)
        background = AeriaStyle.glass(c)
        layoutParams = params(c, top = top)
    }

    /** Carte d'une feuille : elle porte ses propres halos. */
    fun sheetCard(c: Context) = GlassLayout(c).apply {
        orientation = LinearLayout.VERTICAL
        setPadding(dp(c, 20f), dp(c, 10f), dp(c, 20f), dp(c, 20f))
        addView(View(c).apply { background = AeriaStyle.round(c, c.getColor(R.color.aeria_fg3), 3f) },
            LinearLayout.LayoutParams(dp(c, 36f), dp(c, 4f)).apply { gravity = Gravity.CENTER_HORIZONTAL; bottomMargin = dp(c, 14f) })
        layoutParams = params(c)
    }

    /** Teinte exacte, même transparente. */
    fun tint(color: Int): android.content.res.ColorStateList = android.content.res.ColorStateList.valueOf(color)

    fun icon(c: Context, res: Int, color: Int, size: Float = 18f) = ImageView(c).apply {
        setImageResource(res)
        imageTintList = tint(color)
        layoutParams = LinearLayout.LayoutParams(dp(c, size), dp(c, size))
    }

    /** Icône dans un rond teinté, en tête d'une ligne. */
    fun disc(c: Context, res: Int, color: Int, full: Boolean = false, size: Float = 36f) = ImageView(c).apply {
        setImageResource(res)
        imageTintList = tint(if (full) 0xFFFFFFFF.toInt() else color)
        val p = dp(c, size * 0.25f)
        setPadding(p, p, p, p)
        background = AeriaStyle.circle(if (full) color else AeriaStyle.fade(color, 0.15f))
        layoutParams = LinearLayout.LayoutParams(dp(c, size), dp(c, size))
    }

    /** Bouton rond à icône ; `glass` : avec un fond. */
    fun iconButton(c: Context, res: Int, label: String, glass: Boolean = true, tap: () -> Unit) = ImageView(c).apply {
        setImageResource(res)
        imageTintList = tint(c.getColor(R.color.aeria_fg2))
        val p = dp(c, 11f)
        setPadding(p, p, p, p)
        if (glass) background = AeriaStyle.circle(c.getColor(R.color.aeria_glass_a), c.getColor(R.color.aeria_stroke), dp(c, 1f))
        contentDescription = label
        layoutParams = LinearLayout.LayoutParams(dp(c, 42f), dp(c, 42f))
        press(this)
        setOnClickListener { tap() }
    }

    /** Titre de section du dock : petites capitales discrètes, avec ce qu'on peut faire à droite. */
    fun section(c: Context, s: String, icon: Int? = null, end: View? = null, top: Float = 22f) = LinearLayout(c).apply {
        gravity = Gravity.CENTER_VERTICAL
        layoutParams = params(c, top = top)
        if (icon != null) addView(icon(c, icon, c.getColor(R.color.aeria_fg3), 16f).apply { (layoutParams as LinearLayout.LayoutParams).marginEnd = dp(c, 8f) })
        addView(text(c, s.uppercase(Locale.FRENCH), 12.5f, 2, bold = true).apply { letterSpacing = 0.05f }, LinearLayout.LayoutParams(0, WRAP, 1f))
        if (end != null) addView(end)
    }

    /** Petit lien texte, avec une zone d'appui confortable. */
    fun link(c: Context, s: String, tap: () -> Unit) = text(c, s, 13.5f, bold = true).apply {
        setTextColor(AeriaStyle.accent(c))
        gravity = Gravity.CENTER
        setPadding(dp(c, 10f), dp(c, 8f), dp(c, 4f), dp(c, 8f))
        press(this)
        setOnClickListener { tap() }
    }

    /** Pastille à choisir (heures, dossiers). */
    fun chip(c: Context, s: String, on: Boolean, icon: Int? = null, tap: () -> Unit) = LinearLayout(c).apply {
        gravity = Gravity.CENTER
        setPadding(dp(c, 14f), 0, dp(c, 14f), 0)
        minimumHeight = dp(c, 38f)
        val color = if (on) 0xFFFFFFFF.toInt() else c.getColor(R.color.aeria_fg)
        background = if (on) AeriaStyle.round(c, AeriaStyle.accent(c), 19f) else AeriaStyle.glass(c, 19f)
        if (icon != null) addView(icon(c, icon, if (on) color else c.getColor(R.color.aeria_fg2), 15f).apply {
            (layoutParams as LinearLayout.LayoutParams).marginEnd = if (s.isEmpty()) 0 else dp(c, 7f)
        })
        if (s.isNotEmpty()) addView(text(c, s, 14f).apply { setTextColor(color); maxLines = 1 })
        layoutParams = LinearLayout.LayoutParams(WRAP, WRAP).apply { marginEnd = dp(c, 8f) }
        press(this)
        setOnClickListener { tap() }
    }

    /** Écran vide : une icône, ce qui manque, et quoi faire. */
    fun empty(c: Context, icon: Int, title: String, sub: String) = LinearLayout(c).apply {
        orientation = LinearLayout.VERTICAL
        gravity = Gravity.CENTER_HORIZONTAL
        setPadding(dp(c, 24f), dp(c, 56f), dp(c, 24f), dp(c, 24f))
        layoutParams = params(c)
        tag = "vide"
        addView(disc(c, icon, AeriaStyle.accent(c), size = 68f))
        addView(text(c, title, 18f, bold = true).apply { gravity = Gravity.CENTER; setPadding(0, dp(c, 16f), 0, 0) })
        addView(text(c, sub, 14.5f, 2).apply { gravity = Gravity.CENTER; setPadding(0, dp(c, 6f), 0, 0) })
    }

    /** Ce qu'on touche s'enfonce un peu. */
    fun press(v: View) {
        if (!AeriaStyle.animated()) return
        fun to(k: Float, ms: Long) = AnimatorSet().apply {
            playTogether(ObjectAnimator.ofFloat(v, "scaleX", k), ObjectAnimator.ofFloat(v, "scaleY", k))
            duration = ms
        }
        v.stateListAnimator = StateListAnimator().apply {
            addState(intArrayOf(android.R.attr.state_pressed), to(0.96f, 90))
            addState(intArrayOf(), to(1f, 200))
        }
    }

    /** Plein écran, sous les barres du système, aux icônes lisibles dans les deux thèmes. */
    fun edge(a: Activity) {
        a.window.setDecorFitsSystemWindows(false)
        @Suppress("DEPRECATION")
        run { a.window.statusBarColor = 0; a.window.navigationBarColor = 0 }
        a.window.isNavigationBarContrastEnforced = false
        val light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        a.window.decorView.post { a.window.insetsController?.setSystemBarsAppearance(if (AeriaStyle.dark(a)) 0 else light, light) }
    }

    fun button(c: Context, label: String, primary: Boolean = false, onClick: () -> Unit) = Button(c).apply {
        text = label
        isAllCaps = false
        stateListAnimator = null
        press(this)
        maxLines = 1
        ellipsize = android.text.TextUtils.TruncateAt.END
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 14.5f)
        typeface = Typeface.create(null, 550, false)
        setTextColor(if (primary) 0xFFFFFFFF.toInt() else c.getColor(R.color.aeria_fg))
        background = if (primary) AeriaStyle.primaryButton(c) else AeriaStyle.quietButton(c)
        minHeight = dp(c, 46f)
        minimumHeight = dp(c, 46f)
        setPadding(dp(c, 16f), 0, dp(c, 16f), 0)
        setOnClickListener { onClick() }
    }

    /** Curseur de saisie à l'accent d'Aeria, et non à celui du téléphone. */
    fun cursor(e: EditText) {
        val c = e.context
        e.textCursorDrawable = GradientDrawable().apply { setColor(AeriaStyle.accent(c)); setSize(dp(c, 2f), 0); cornerRadius = dp(c, 1f).toFloat() }
    }

    fun field(c: Context, hint: String, type: Int = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES) = EditText(c).apply {
        this.hint = hint
        cursor(this)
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
        lateinit var root: View
        drag(card) { hide(root, close) }
        // Le verre laisse voir ce qu'il y a derrière : ici, cela gênerait la lecture.
        card.setBackgroundColor(AeriaStyle.solid(c))
        // Le cadre garde les marges : `fitsSystemWindows` remplace celles de la vue qui le porte.
        val frame = FrameLayout(c).apply {
            val p = dp(c, 12f)
            setPadding(p, p, p, p)
            addView(card, FrameLayout.LayoutParams(MATCH, WRAP))
        }
        root = FrameLayout(c).apply {
            fitsSystemWindows = true
            setBackgroundColor(AeriaStyle.fade(0xFF000000.toInt(), 0.5f))
            setOnClickListener { hide(this, close) }
            addView(frame, FrameLayout.LayoutParams(MATCH, WRAP, Gravity.BOTTOM))
        }
        if (AeriaStyle.animated()) {
            root.alpha = 0f
            root.animate().alpha(1f).setDuration(160).start()
            card.translationY = dp(c, 160f).toFloat()
            card.animate().translationY(0f).setDuration(320).setInterpolator(android.view.animation.DecelerateInterpolator(2f)).start()
        }
        return root
    }

    /** Referme une feuille ouverte par `sheet`, puis appelle `end`. */
    fun hide(root: View, end: () -> Unit) {
        if (!AeriaStyle.animated() || !root.isAttachedToWindow) { end(); return }
        if (root.tag == "fermée") return
        root.tag = "fermée"
        val card = ((root as ViewGroup).getChildAt(0) as ViewGroup).getChildAt(0)
        card.animate().translationY(card.height + dp(root.context, 60f).toFloat()).setDuration(200).setInterpolator(android.view.animation.AccelerateInterpolator()).start()
        root.animate().alpha(0f).setDuration(200).withEndAction(end).start()
    }

    /** La feuille se tire vers le bas par sa poignée (le haut de la carte). */
    fun drag(card: View, close: () -> Unit) {
        var y0 = -1f
        card.setOnTouchListener { v, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> { y0 = if (e.y < dp(v.context, 56f)) e.rawY else -1f; y0 >= 0 }
                MotionEvent.ACTION_MOVE -> { if (y0 >= 0) v.translationY = (e.rawY - y0).coerceAtLeast(0f); y0 >= 0 }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    if (y0 >= 0 && v.translationY > dp(v.context, 80f)) close() else v.animate().translationY(0f).setDuration(200).start()
                    y0 >= 0
                }
                else -> false
            }
        }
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

    /** Jour court d'une note : « 14:05 » aujourd'hui, « Hier », sinon la date. */
    fun dayText(ms: Long): String {
        val (day, hour) = whenText(ms).split(" · ")
        return if (day == "Aujourd'hui") hour else day
    }

    /** « dans 5 min », « dans 2 h », « dans 3 j » ; après l'heure : « C'est l'heure ». */
    fun inText(ms: Long, now: Long = System.currentTimeMillis()): String {
        val min = (ms - now + 59_999) / 60_000
        return when {
            ms <= now -> "C'est l'heure"
            min < 60 -> "dans $min min"
            min < 24 * 60 -> "dans ${min / 60} h" + if (min < 180 && min % 60 >= 5) " ${min % 60}" else ""
            else -> "dans ${min / 1440} j"
        }
    }

    private fun dayIndex(c: Calendar) = c.get(Calendar.YEAR) * 400 + c.get(Calendar.DAY_OF_YEAR)
}

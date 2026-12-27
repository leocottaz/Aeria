package fr.aeria.assistant

import android.text.InputType
import android.view.Gravity
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.ImageView
import android.widget.LinearLayout

/** L'onglet Aeria : conversation, et saisie posée au-dessus de la barre. */
class ChatTab(private val a: MainActivity) {
    private var draft = ""
    private var field: EditText? = null
    private var list: LinearLayout? = null
    /** Ce qui est affiché : la liste n'est refaite que si une bulle a changé (une sélection de texte y survit). */
    private var shown = ""

    private fun dp(v: Float) = Ui.dp(a, v)

    fun who(): String = if (PhoneChat.available(a)) Bubbles.who(a) else "Pas encore réglé"

    fun focus() {
        val f = field ?: return
        f.requestFocus()
        f.postDelayed({ a.getSystemService(InputMethodManager::class.java).showSoftInput(f, 0) }, 120)
    }

    fun build() {
        field = null
        list = null
        shown = ""
        if (!PhoneChat.available(a)) {
            a.add(hello("Discuter avec Aeria", "Par ton PC, où Claude Code répond : connecte ce téléphone au même compte. " +
                "Ou avec un modèle téléchargé sur le téléphone, sans PC ni internet."))
            a.add(Ui.button(a, "Ouvrir les réglages", primary = true) { a.open(MainActivity.Tab.SETTINGS) }.apply {
                layoutParams = LinearLayout.LayoutParams(Ui.WRAP, Ui.WRAP).apply { gravity = Gravity.CENTER_HORIZONTAL; topMargin = dp(20f) }
            })
            return
        }
        a.action.addView(Ui.iconButton(a, R.drawable.l_pen, "Nouvelle conversation") {
            if (PhoneChat.ordered(a).isEmpty()) return@iconButton focus()
            Sheet.confirm(a, "Nouvelle conversation ?", "La conversation actuelle est effacée, sur tous tes appareils.", "Effacer", danger = true) {
                PhoneChat.reset(a); a.update()
            }
        })
        val l = LinearLayout(a).apply { orientation = LinearLayout.VERTICAL; layoutParams = Ui.params(a) }
        list = l
        a.add(l)

        val f = EditText(a).apply {
            hint = "Écris à Aeria…"
            Ui.cursor(this)
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES or InputType.TYPE_TEXT_FLAG_MULTI_LINE
            maxLines = 5
            minHeight = dp(54f)
            textSize = 15.5f
            setTextColor(a.getColor(R.color.aeria_fg))
            setHintTextColor(a.getColor(R.color.aeria_fg3))
            setPadding(dp(20f), dp(14f), dp(8f), dp(14f))
            background = null
            setText(draft)
        }
        field = f
        val send = ImageView(a).apply {
            setImageResource(R.drawable.l_up)
            imageTintList = Ui.tint(0xFFFFFFFF.toInt())
            background = AeriaStyle.sendButton(a)
            setPadding(dp(11f), dp(11f), dp(11f), dp(11f))
            contentDescription = "Envoyer"
            Ui.press(this)
            setOnClickListener {
                val t = draft.trim()
                if (t.isEmpty()) return@setOnClickListener
                performHapticFeedback(android.view.HapticFeedbackConstants.CONFIRM)
                PhoneChat.send(a, t)
                f.setText("")
                a.update()
            }
        }
        // Rien à envoyer : le bouton s'efface.
        fun dim() { send.animate().alpha(if (draft.isBlank()) 0.45f else 1f).setDuration(150).start() }
        f.addTextChangedListener(a.typed { draft = it; dim() })
        dim()
        a.composer.addView(LinearLayout(a).apply {
            gravity = Gravity.BOTTOM
            background = AeriaStyle.round(a, a.floating(), 27f, a.getColor(R.color.aeria_stroke))
            elevation = dp(8f).toFloat()
            addView(f, LinearLayout.LayoutParams(0, Ui.WRAP, 1f))
            addView(send, LinearLayout.LayoutParams(dp(42f), dp(42f)).apply { setMargins(0, 0, dp(6f), dp(6f)) })
        }, LinearLayout.LayoutParams(Ui.MATCH, Ui.WRAP))
        a.fill = { fill() }
    }

    private fun hello(title: String, sub: String) = LinearLayout(a).apply {
        orientation = LinearLayout.VERTICAL
        gravity = Gravity.CENTER_HORIZONTAL
        setPadding(dp(12f), dp(54f), dp(12f), 0)
        layoutParams = Ui.params(a)
        addView(OrbView(a), LinearLayout.LayoutParams(dp(112f), dp(112f)))
        addView(Ui.text(a, title, 21f, bold = true).apply { gravity = Gravity.CENTER; setPadding(0, dp(14f), 0, 0) })
        addView(Ui.text(a, sub, 14.5f, 1).apply { gravity = Gravity.CENTER; setPadding(0, dp(8f), 0, 0) })
    }

    private fun fill() {
        val list = list ?: return
        val items = PhoneChat.ordered(a)
        val now = items.joinToString("\n") { it.toString() + PhoneChat.late(it) }
        if (now == shown && list.childCount > 0) return
        shown = now
        list.removeAllViews()
        if (items.isEmpty()) {
            val h = hello("Que puis-je faire pour toi ?", PhoneChat.who(a))
            for (s in listOf("Qu'est-ce que j'ai à faire aujourd'hui ?", "Rappelle-moi demain à 9 h de…", "Ajoute une tâche : …")) {
                h.addView(Ui.chip(a, s, false) {
                    val t = s.removeSuffix("…").removeSuffix(" ")
                    field?.apply { setText(t); setSelection(t.length) }
                    focus()
                }.apply { layoutParams = LinearLayout.LayoutParams(Ui.WRAP, Ui.WRAP).apply { topMargin = dp(if (h.childCount == 3) 22f else 9f) } })
            }
            list.addView(h)
            return
        }
        Bubbles.fill(a, list, items)
        a.scroll.post { a.scroll.smoothScrollTo(0, a.content.height) }
    }
}

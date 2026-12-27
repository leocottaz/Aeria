package fr.aeria.assistant

import android.content.Context
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.TextView
import org.json.JSONObject

/** Les bulles d'une conversation, communes à l'onglet Aeria et au panneau d'assistant. */
object Bubbles {
    /** Qui répond, en quelques mots. */
    fun who(c: Context): String = when (LocalAssistant.mode(c)) {
        "phone" -> "Sur ce téléphone"
        "auto" -> "PC, sinon téléphone"
        else -> "Claude Code, sur ton PC"
    }

    /** Ajoute les messages `items` (`PhoneChat.ordered`) à `list`. */
    fun fill(c: Context, list: LinearLayout, items: List<JSONObject>) {
        for ((i, m) in items.withIndex()) {
            val id = "c:" + m.optString("id")
            if (m.optString("role") == "user") {
                list.addView(bubble(c, m.optString("text"), mine = true, screen = m.optString("screen").isNotEmpty()).apply { tag = id })
                val answered = items.getOrNull(i + 1)?.optString("role") == "assistant"
                if (!answered && !m.optBoolean("local")) {
                    if (PhoneChat.late(m)) list.addView(small(c, "En attente du PC… Il est allumé, avec Aeria ouverte ?"))
                    else list.addView(thinking(c).apply { tag = "réfléchit" })
                }
            } else {
                val state = m.optString("state")
                val text = m.optString("text")
                list.addView(when {
                    state == "error" -> bubble(c, text, mine = false, error = true)
                    text.isEmpty() -> thinking(c)
                    else -> bubble(c, text + if (state == "writing") " ▍" else "", mine = false)
                }.apply { tag = id })
                // Réponse écrite par le modèle du téléphone.
                if (m.optString("id").startsWith("l-") && state != "error") list.addView(small(c, "Sur ce téléphone · ${m.optString("by")}"))
            }
        }
    }

    private fun small(c: Context, s: String) = Ui.text(c, s, 12f, 2).apply { setPadding(Ui.dp(c, 8f), Ui.dp(c, 6f), 0, 0) }

    private fun thinking(c: Context) = LinearLayout(c).apply {
        setPadding(0, Ui.dp(c, 10f), 0, 0)
        contentDescription = "Aeria réfléchit"
        addView(LinearLayout(c).apply { background = AeriaStyle.botBubble(c); setPadding(Ui.dp(c, 16f), Ui.dp(c, 10f), Ui.dp(c, 14f), Ui.dp(c, 10f)); addView(DotsView(c)) })
    }

    private fun bubble(c: Context, text: String, mine: Boolean, error: Boolean = false, screen: Boolean = false): View {
        val t = TextView(c).apply {
            this.text = PhoneChat.markdown(text)
            setTextSize(android.util.TypedValue.COMPLEX_UNIT_SP, 15.5f)
            setTextIsSelectable(true)
            setLineSpacing(Ui.dp(c, 3f).toFloat(), 1f)
            setTextColor(if (mine) 0xFFFFFFFF.toInt() else if (error) AeriaStyle.RED else c.getColor(R.color.aeria_fg))
            setPadding(Ui.dp(c, 15f), Ui.dp(c, 10f), Ui.dp(c, 15f), Ui.dp(c, 11f))
            background = if (mine) AeriaStyle.userBubble(c) else AeriaStyle.botBubble(c)
        }
        return LinearLayout(c).apply {
            orientation = LinearLayout.VERTICAL
            gravity = if (mine) Gravity.END else Gravity.START
            setPadding(if (mine) Ui.dp(c, 52f) else 0, Ui.dp(c, 10f), if (mine) 0 else Ui.dp(c, 28f), 0)
            addView(t, LinearLayout.LayoutParams(Ui.WRAP, Ui.WRAP))
            if (screen) addView(small(c, "Avec le texte de l'écran").apply { setPadding(0, Ui.dp(c, 4f), Ui.dp(c, 4f), 0) })
        }
    }
}

package fr.aeria.assistant

import android.app.Activity
import android.app.Dialog
import android.view.Gravity
import android.view.View
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.widget.LinearLayout
import android.widget.ScrollView

/** Feuilles en bas de l'écran : menus, questions et petites saisies, à la place des fenêtres d'Android. */
object Sheet {
    class Item(val label: String, val icon: Int, val danger: Boolean = false, val run: () -> Unit)

    fun open(a: Activity, title: String?, sub: String? = null, keyboard: Boolean = false, build: (LinearLayout, () -> Unit) -> Unit): Dialog {
        val d = Dialog(a, R.style.AeriaShare)
        val body = LinearLayout(a).apply { orientation = LinearLayout.VERTICAL }
        if (title != null) body.addView(Ui.heading(a, title).apply { maxLines = 3; ellipsize = android.text.TextUtils.TruncateAt.END })
        if (sub != null) body.addView(Ui.text(a, sub, 14f, 1).apply { layoutParams = Ui.params(a, top = 6f) })
        val card = Ui.sheetCard(a).apply {
            addView(ScrollView(a).apply { isVerticalScrollBarEnabled = false; addView(body) }, Ui.params(a, weight = 1f))
        }
        val root = Ui.sheet(a, card) { d.dismiss() }
        build(body) { Ui.hide(root) { d.dismiss() } }
        d.setContentView(root)
        d.window?.apply {
            setLayout(WindowManager.LayoutParams.MATCH_PARENT, WindowManager.LayoutParams.MATCH_PARENT)
            setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE or
                if (keyboard) WindowManager.LayoutParams.SOFT_INPUT_STATE_VISIBLE else WindowManager.LayoutParams.SOFT_INPUT_STATE_UNSPECIFIED)
        }
        if (!a.isFinishing) d.show()
        return d
    }

    fun menu(a: Activity, title: String?, items: List<Item>, sub: String? = null) = open(a, title, sub) { body, close ->
        for ((i, x) in items.withIndex()) {
            val color = if (x.danger) AeriaStyle.RED else a.getColor(R.color.aeria_fg)
            body.addView(LinearLayout(a).apply {
                gravity = Gravity.CENTER_VERTICAL
                minimumHeight = Ui.dp(a, 52f)
                layoutParams = Ui.params(a, top = if (i == 0) 8f else 0f)
                addView(Ui.icon(a, x.icon, if (x.danger) color else a.getColor(R.color.aeria_fg2), 20f))
                addView(Ui.text(a, x.label, 15.5f).apply { setTextColor(color); setPadding(Ui.dp(a, 16f), 0, 0, 0) })
                Ui.press(this)
                setOnClickListener { close(); x.run() }
            })
        }
    }

    fun confirm(a: Activity, title: String, text: String, yes: String, danger: Boolean = false, no: String = "Annuler", ok: () -> Unit) = open(a, title, text) { body, close ->
        val go = Ui.button(a, yes, primary = true) { close(); ok() }
        if (danger) go.background = AeriaStyle.round(a, AeriaStyle.RED, 12f)
        body.addView(Ui.even(a, 20f, Ui.button(a, no) { close() }, go))
    }

    fun ask(a: Activity, title: String, initial: String, hint: String, yes: String = "Enregistrer", ok: (String) -> Unit) = open(a, title, keyboard = true) { body, close ->
        val f = Ui.field(a, hint).apply {
            setText(initial); setSelection(initial.length)
            layoutParams = Ui.params(a, top = 14f)
            imeOptions = EditorInfo.IME_ACTION_DONE
        }
        fun done() { val s = f.text.toString().trim(); if (s.isEmpty()) return; close(); ok(s) }
        f.setOnEditorActionListener { _, _, _ -> done(); true }
        body.addView(f)
        body.addView(Ui.even(a, 14f, Ui.button(a, "Annuler") { close() }, Ui.button(a, yes, primary = true) { done() }))
        f.requestFocus()
    }
}

package fr.aeria.assistant

import android.app.Activity
import android.graphics.Color
import android.os.Build
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.Toast
import org.json.JSONArray
import org.json.JSONObject
import java.util.Calendar

/** Texte ou lien partagé depuis une autre appli : une feuille en bas de l'écran en fait une tâche, un rappel ou une note. */
object ShareText {
    /** Au-delà, une tâche ou un rappel devient illisible ; une note garde tout. */
    const val LINE_MAX = 300
    private const val TEXT_MAX = 50_000
    private const val TITLE_MAX = 80

    /** Un navigateur partage l'adresse, et le titre de la page à part : on garde les deux. */
    fun compose(subject: String?, text: String?): String {
        val t = text.orEmpty().replace("\r\n", "\n").trim().take(TEXT_MAX)
        val s = subject.orEmpty().trim().split(Regex("\\s+")).joinToString(" ")
        return when {
            s.isEmpty() || t.contains(s) -> t
            t.isEmpty() -> s
            else -> "$s\n$t"
        }
    }

    private fun cut(s: String, max: Int): String {
        if (s.length <= max) return s
        val end = s.lastIndexOf(' ', max - 1).takeIf { it > max / 2 } ?: (max - 1)
        // Jamais au milieu d'un emoji.
        return s.substring(0, if (Character.isHighSurrogate(s[end - 1])) end - 1 else end).trimEnd() + "…"
    }

    /** Une seule ligne, pour une tâche ou un rappel. */
    fun line(s: String) = cut(s.trim().split(Regex("\\s+")).joinToString(" "), LINE_MAX)

    /** Titre et texte d'une note. */
    fun note(s: String): Pair<String, String> {
        val t = s.trim()
        val first = t.substringBefore('\n').trim()
        val host = Regex("^https?://(?:www\\.)?([^/\\s?#]+)\\S*$").find(t)?.groupValues?.get(1)
        return when {
            host != null -> host to t
            first.length > TITLE_MAX -> cut(first, TITLE_MAX) to t
            else -> first to t.substringAfter('\n', "").trim('\n')
        }
    }

    fun addTask(a: Activity, s: String) = synchronized(AeriaSync) {
        val l = AeriaSync.load(a, "todos")
        l.put(JSONObject().put("id", AeriaSync.uid()).put("text", line(s)).put("done", false).put("star", false)
            .put("created", System.currentTimeMillis()).put("doneAt", 0))
        AeriaSync.save(a, "todos", l)
    }

    fun addNote(a: Activity, s: String) = synchronized(AeriaSync) {
        val (title, body) = note(s)
        val l = AeriaSync.load(a, "notes")
        val out = JSONArray().put(JSONObject().put("id", AeriaSync.uid()).put("title", title)
            .put("html", if (body.isEmpty()) "" else NoteText.toHtml(body))
            .put("theme", "verre").put("folder", "").put("updated", System.currentTimeMillis()))
        for (i in 0 until l.length()) out.put(l.get(i))
        AeriaSync.save(a, "notes", out)
    }

    /** Heures proposées pour un rappel ; « Ce soir » disparaît quand il est trop tard. */
    fun times(now: Long): List<Pair<String, Long>> {
        fun at(day: Int, hour: Int) = Calendar.getInstance().apply {
            timeInMillis = now
            add(Calendar.DAY_OF_MONTH, day)
            set(Calendar.HOUR_OF_DAY, hour); set(Calendar.MINUTE, 0); set(Calendar.SECOND, 0); set(Calendar.MILLISECOND, 0)
        }.timeInMillis
        val evening = at(0, 19)
        return listOfNotNull(
            "Dans 1 h" to now + 3_600_000,
            ("Ce soir, 19 h" to evening).takeIf { evening - now > 1_800_000 },
            "Demain, 9 h" to at(1, 9),
        )
    }

    /** La feuille : le texte, modifiable, puis un appui suffit. */
    fun show(a: Activity, text: String) {
        fun dp(v: Float) = Ui.dp(a, v)
        fun end(said: String) {
            AeriaSync.changed()
            Toast.makeText(a.applicationContext, said, Toast.LENGTH_SHORT).show()
            a.finish()
        }
        val field = Ui.field(a, "Texte", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES or InputType.TYPE_TEXT_FLAG_MULTI_LINE).apply {
            layoutParams = Ui.params(a, top = 12f)
            gravity = Gravity.TOP
            maxLines = 6
            setText(text)
        }
        /** Texte du champ, s'il en reste. */
        fun said(f: (String) -> Unit) {
            val s = field.text.toString().trim()
            if (s.isEmpty()) field.requestFocus() else f(s)
        }
        fun remind(due: Long) = said { s ->
            Reminders.add(a, line(s), due, "none")
            val mute = Build.VERSION.SDK_INT >= 33 &&
                a.checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) != android.content.pm.PackageManager.PERMISSION_GRANTED
            end("Rappel ajouté : ${Ui.whenText(due)}" + if (mute) "\nAutorise les notifications dans Aeria pour qu'il sonne." else "")
        }
        val now = System.currentTimeMillis()
        val choices = times(now).map { (label, due) -> Ui.button(a, label) { remind(due) } } +
            Ui.button(a, "Choisir…") { Ui.pickTime(a, now + 3_600_000) { remind(it) } }
        /** Boutons de même largeur sur toute la ligne. */
        fun even(top: Float, vararg v: View) = Ui.row(a, *v, top = top).apply {
            for (x in v) (x.layoutParams as LinearLayout.LayoutParams).apply { width = 0; weight = 1f }
        }
        // Deux par ligne : aucun n'est caché sur le côté.
        val hours = LinearLayout(a).apply {
            orientation = LinearLayout.VERTICAL
            visibility = View.GONE
            layoutParams = Ui.params(a)
            for (two in choices.chunked(2)) addView(even(8f, *two.toTypedArray()))
        }
        val kinds = even(12f,
            Ui.button(a, "Tâche", primary = true) { said { addTask(a, it); end("Tâche ajoutée ✓") } },
            Ui.button(a, "Rappel") { hours.visibility = if (hours.visibility == View.GONE) View.VISIBLE else View.GONE },
            Ui.button(a, "Note") { said { addNote(a, it); end("Note ajoutée ✓") } })

        val sheet = Ui.card(a, 0f).apply {
            isClickable = true // un appui à côté ferme, pas un appui dessus
            // Le verre laisse voir ce qu'il y a derrière : ici, l'appli d'origine gênerait la lecture.
            setBackgroundColor(a.getColor(R.color.aeria_fill) or 0xFF000000.toInt())
            addView(Ui.heading(a, "Ajouter à Aeria"))
            addView(field)
            if (text.length > LINE_MAX) addView(Ui.text(a, "Texte long : une tâche ou un rappel n'en garde que le début, une note garde tout.", 12.5f, 2)
                .apply { layoutParams = Ui.params(a, top = 8f) })
            addView(kinds)
            addView(hours)
        }
        val root = FrameLayout(a).apply {
            fitsSystemWindows = true
            setBackgroundColor(AeriaStyle.fade(Color.BLACK, 0.5f))
            setOnClickListener { a.finish() }
            // Le cadre garde les marges : `fitsSystemWindows` remplace celles de la vue qui le porte.
            addView(FrameLayout(a).apply {
                setPadding(dp(12f), dp(12f), dp(12f), dp(12f))
                addView(sheet, FrameLayout.LayoutParams(Ui.MATCH, Ui.WRAP))
            }, FrameLayout.LayoutParams(Ui.MATCH, Ui.WRAP, Gravity.BOTTOM))
        }
        a.setContentView(root)
        if (AeriaStyle.animated()) {
            root.alpha = 0f
            root.animate().alpha(1f).setDuration(160).start()
            sheet.translationY = dp(120f).toFloat()
            sheet.animate().translationY(0f).setDuration(280).setInterpolator(android.view.animation.DecelerateInterpolator(2f)).start()
        }
    }
}

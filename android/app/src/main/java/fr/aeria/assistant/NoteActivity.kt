package fr.aeria.assistant

import android.app.Activity
import android.app.AlertDialog
import android.graphics.Typeface
import android.os.Bundle
import android.text.InputType
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import org.json.JSONObject

/**
 * Une note, modifiable sur le téléphone. Le texte suit `NoteText` (une ligne par paragraphe) ; la note n'est
 * réécrite que si on la change, pour garder la mise en forme faite sur le PC.
 */
class NoteActivity : Activity() {
    private lateinit var id: String
    private lateinit var title: EditText
    private lateinit var body: EditText
    private lateinit var folderBtn: TextView
    private var origTitle = ""
    private var origBody = ""
    private var folder = ""
    private var origFolder = ""
    private var deleted = false

    private fun dp(v: Float) = Ui.dp(this, v)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        id = intent.getStringExtra("id") ?: return finish()
        val n = note() ?: return finish()

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(getColor(R.color.aeria_fill))
            fitsSystemWindows = true
        }
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(8f), dp(8f), dp(12f), dp(4f))
        }
        bar.addView(link("‹ Notes") { finish() })
        bar.addView(View(this), LinearLayout.LayoutParams(0, 1, 1f))
        folderBtn = link("") { chooseFolder() }
        bar.addView(folderBtn)
        bar.addView(link("Supprimer") { confirmDelete() })
        root.addView(bar)

        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(20f), dp(4f), dp(20f), dp(24f))
        }
        if (NoteText.rich(n.optString("html"))) {
            col.addView(Ui.text(this, "Cette note a du gras, de l'italique ou du surligné : la modifier ici enlève cette mise en forme.", 12.5f, 2)
                .apply { setPadding(0, 0, 0, dp(8f)) })
        }
        title = plain("Titre", 24f, bold = true).apply { inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES }
        body = plain("Écris ta note…", 16f).apply {
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
            gravity = Gravity.TOP
            minLines = 8
            setLineSpacing(dp(4f).toFloat(), 1f)
        }
        col.addView(title)
        col.addView(body, Ui.params(this, top = 6f))
        val scroll = ScrollView(this).apply { isFillViewport = true; addView(col) }
        root.addView(scroll, LinearLayout.LayoutParams(Ui.MATCH, 0, 1f))

        // Mise en forme des lignes : case à cocher, puce, titre.
        val tools = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(dp(12f), dp(6f), dp(12f), dp(8f))
            setBackgroundColor(getColor(R.color.aeria_glass_b))
        }
        for ((label, prefix) in listOf("☐ Case" to "☐ ", "• Puce" to "• ", "# Titre" to "# ", "☑ Cocher" to "")) {
            tools.addView(link(label) { if (prefix.isEmpty()) toggleCheck() else togglePrefix(prefix) },
                LinearLayout.LayoutParams(0, Ui.WRAP, 1f))
        }
        root.addView(tools)
        setContentView(root)
        load(n)
        if (intent.getBooleanExtra("new", false)) title.requestFocus()
    }

    private fun link(s: String, f: () -> Unit) = TextView(this).apply {
        text = s
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
        setTextColor(AeriaStyle.accent(this@NoteActivity))
        gravity = Gravity.CENTER
        setPadding(dp(10f), dp(10f), dp(10f), dp(10f))
        setOnClickListener { f() }
    }

    private fun plain(hint: String, size: Float, bold: Boolean = false) = EditText(this).apply {
        this.hint = hint
        background = null
        setPadding(0, dp(6f), 0, dp(6f))
        setTextSize(TypedValue.COMPLEX_UNIT_SP, size)
        setTextColor(getColor(R.color.aeria_fg))
        setHintTextColor(getColor(R.color.aeria_fg3))
        if (bold) typeface = Typeface.create(null, 650, false)
    }

    private fun note(): JSONObject? {
        val a = AeriaSync.load(this, "notes")
        return (0 until a.length()).mapNotNull { a.optJSONObject(it) }.firstOrNull { it.optString("id") == id }
    }

    private fun load(n: JSONObject) {
        origTitle = n.optString("title")
        origBody = NoteText.toText(n.optString("html"))
        folder = n.optString("folder")
        origFolder = folder
        title.setText(origTitle)
        body.setText(origBody)
        showFolder()
    }

    private fun folders() = AeriaSync.load(this, "noteFolders").let { a -> (0 until a.length()).mapNotNull { a.optJSONObject(it) } }

    private fun showFolder() {
        val name = folders().firstOrNull { it.optString("id") == folder }?.optString("name")
        folderBtn.text = if (name.isNullOrBlank()) "📁 Aucun" else "📁 $name"
    }

    private fun chooseFolder() {
        val fs = folders().sortedBy { it.optString("name").lowercase() }
        val labels = listOf("Aucun dossier") + fs.map { it.optString("name").ifBlank { "Sans nom" } }
        AlertDialog.Builder(this).setTitle("Dossier").setItems(labels.toTypedArray()) { _, i ->
            folder = if (i == 0) "" else fs[i - 1].optString("id")
            showFolder()
        }.show()
    }

    /** Ligne du curseur : début et fin. */
    private fun line(): Pair<Int, Int> {
        val t = body.text.toString()
        val at = body.selectionStart.coerceIn(0, t.length)
        val start = t.lastIndexOf('\n', at - 1) + 1
        val end = t.indexOf('\n', at).let { if (it < 0) t.length else it }
        return start to end
    }

    private val prefixes = listOf("☐ ", "☑ ", "• ", "## ", "# ", "> ")

    private fun togglePrefix(p: String) {
        val (start, end) = line()
        val l = body.text.substring(start, end)
        val old = prefixes.firstOrNull { l.startsWith(it) }
        val cursor = body.selectionStart
        body.text.replace(start, start + (old?.length ?: 0), if (old == p) "" else p)
        val shift = (if (old == p) 0 else p.length) - (old?.length ?: 0)
        body.setSelection((cursor + shift).coerceIn(start, body.text.length))
        body.requestFocus()
    }

    private fun toggleCheck() {
        val (start, end) = line()
        val l = body.text.substring(start, end)
        when {
            l.startsWith("☐ ") -> body.text.replace(start, start + 1, "☑")
            l.startsWith("☑ ") -> body.text.replace(start, start + 1, "☐")
            else -> togglePrefix("☐ ")
        }
    }

    private fun dirty() = title.text.toString() != origTitle || body.text.toString() != origBody || folder != origFolder

    private fun save() {
        if (deleted) return
        val a = AeriaSync.load(this, "notes")
        val i = (0 until a.length()).firstOrNull { a.optJSONObject(it)?.optString("id") == id } ?: return
        val blank = title.text.isBlank() && body.text.isBlank()
        if (blank && intent.getBooleanExtra("new", false)) {
            // Note créée puis laissée vide : on ne la garde pas.
            a.remove(i)
            AeriaSync.save(this, "notes", a)
            return
        }
        if (!dirty()) return
        val n = a.getJSONObject(i)
        n.put("title", title.text.toString().trim())
        if (body.text.toString() != origBody) n.put("html", NoteText.toHtml(body.text.toString()))
        n.put("folder", folder).put("updated", System.currentTimeMillis())
        AeriaSync.save(this, "notes", a)
        origTitle = title.text.toString(); origBody = body.text.toString(); origFolder = folder
    }

    private fun confirmDelete() {
        AlertDialog.Builder(this).setTitle("Supprimer cette note ?")
            .setMessage("Elle disparaît aussi de tes autres appareils.")
            .setPositiveButton("Supprimer") { _, _ ->
                val a = AeriaSync.load(this, "notes")
                (0 until a.length()).firstOrNull { a.optJSONObject(it)?.optString("id") == id }?.let { a.remove(it) }
                AeriaSync.save(this, "notes", a)
                deleted = true
                finish()
            }
            .setNegativeButton("Annuler", null).show()
    }

    /** Changement venu d'un autre appareil : on recharge si rien n'est en cours ici ; note supprimée → on ferme. */
    private val refresh: () -> Unit = {
        val n = note()
        if (n == null) { deleted = true; finish() }
        else if (!dirty()) load(n)
        else showFolder()
    }

    override fun onResume() {
        super.onResume()
        AeriaSync.onChange(refresh)
        AeriaSync.startLive(this)
    }

    override fun onPause() {
        super.onPause()
        save()
        AeriaSync.offChange(refresh)
        AeriaSync.stopLive()
    }
}

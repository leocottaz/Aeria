package fr.aeria.assistant

import android.app.Activity
import android.graphics.Paint
import android.graphics.Typeface
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.LayerDrawable
import android.os.Bundle
import android.text.Editable
import android.text.InputType
import android.text.Spanned
import android.text.TextWatcher
import android.text.style.BackgroundColorSpan
import android.text.style.ForegroundColorSpan
import android.text.style.RelativeSizeSpan
import android.text.style.StrikethroughSpan
import android.text.style.StyleSpan
import android.text.style.UnderlineSpan
import android.view.MotionEvent
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import org.json.JSONObject

/**
 * Une note, modifiable sur le téléphone avec la même mise en forme que le dock : gras, italique, souligné, barré,
 * surligné (style de chaque caractère dans [masks]), titres, listes, cases à cocher, citation, thème de fond.
 * Le texte suit `NoteText` (une ligne par paragraphe, marqueur en début de ligne) ; la note n'est réécrite que si on la change.
 */
class NoteActivity : Activity() {
    private lateinit var id: String
    private lateinit var title: EditText
    private lateinit var body: EditText
    private lateinit var folderBtn: LinearLayout
    private var origTitle = ""
    private var folder = ""
    private var origFolder = ""
    private var deleted = false
    private var theme = "verre"
    private var origTheme = "verre"
    private var origHtml = ""
    private lateinit var root: LinearLayout

    /** Style de chaque caractère du corps (NoteText.BOLD…), tenu à jour à chaque frappe. */
    private var masks = IntArray(0)
    /** Style choisi sans sélection, pour le prochain texte tapé à [penAt]. */
    private var pen: Int? = null
    private var penAt = -1
    private var loading = false
    private var fixing = false
    private var newline = -1
    private val buttons = mutableListOf<Pair<TextView, () -> Boolean>>()

    // Mise en forme du texte (comptée dans masks) et décor des paragraphes (recalculé), dans des classes à part.
    private class Bold : StyleSpan(Typeface.BOLD)
    private class Italic : StyleSpan(Typeface.ITALIC)
    private class Under : UnderlineSpan()
    private class Strike : StrikethroughSpan()
    private class Mark : BackgroundColorSpan(0x61FFD65A)
    private interface Deco
    private class Big(f: Float) : RelativeSizeSpan(f), Deco
    private class Heavy : StyleSpan(Typeface.BOLD), Deco
    private class Tint(c: Int) : ForegroundColorSpan(c), Deco
    private class Done : StrikethroughSpan(), Deco

    private val inline = listOf(NoteText.BOLD to Bold::class.java, NoteText.ITALIC to Italic::class.java,
        NoteText.UNDER to Under::class.java, NoteText.STRIKE to Strike::class.java, NoteText.MARK to Mark::class.java)

    private fun make(bit: Int): Any = when (bit) {
        NoteText.BOLD -> Bold(); NoteText.ITALIC -> Italic(); NoteText.UNDER -> Under(); NoteText.STRIKE -> Strike(); else -> Mark()
    }

    private fun dp(v: Float) = Ui.dp(this, v)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        id = intent.getStringExtra("id") ?: return finish()
        val n = note() ?: return finish()

        Ui.edge(this)
        root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setOnApplyWindowInsetsListener { v, i ->
                val b = i.getInsets(android.view.WindowInsets.Type.systemBars() or android.view.WindowInsets.Type.displayCutout() or android.view.WindowInsets.Type.ime())
                v.setPadding(b.left, b.top, b.right, b.bottom)
                android.view.WindowInsets.CONSUMED
            }
        }
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(16f), dp(12f), dp(16f), dp(6f))
        }
        bar.addView(Ui.iconButton(this, R.drawable.l_back, "Retour aux notes") { finish() })
        bar.addView(View(this), LinearLayout.LayoutParams(0, 1, 1f))
        folderBtn = LinearLayout(this)
        bar.addView(folderBtn)
        bar.addView(Ui.iconButton(this, R.drawable.l_palette, "Fond de la note") { chooseTheme() })
        bar.addView(Ui.iconButton(this, R.drawable.l_trash, "Supprimer la note") { confirmDelete() }.apply { (layoutParams as LinearLayout.LayoutParams).marginStart = dp(8f) })
        root.addView(bar)

        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(22f), dp(10f), dp(22f), dp(24f))
        }
        title = plain("Titre", 26f, bold = true).apply { inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES }
        body = object : EditText(this) {
            override fun onSelectionChanged(a: Int, b: Int) {
                super.onSelectionChanged(a, b)
                selectionMoved(a, b)
            }
        }.also { style(it, "Écris ta note…", 16f) }.apply {
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
            gravity = Gravity.TOP
            minLines = 8
            setLineSpacing(dp(4f).toFloat(), 1f)
        }
        col.addView(title)
        col.addView(body, Ui.params(this, top = 6f))
        val scroll = ScrollView(this).apply {
            isFillViewport = true
            isVerticalFadingEdgeEnabled = true
            setFadingEdgeLength(dp(20f))
            isVerticalScrollBarEnabled = false
            addView(col)
        }
        root.addView(scroll, LinearLayout.LayoutParams(Ui.MATCH, 0, 1f))

        // Barre de mise en forme, comme celle du dock.
        val tools = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(6f), dp(4f), dp(6f), dp(4f))
        }
        fun tool(label: CharSequence, active: () -> Boolean, f: () -> Unit, look: TextView.() -> Unit = {}) {
            val t = link("") { f(); refreshTools() }.apply {
                text = label
                setTextColor(getColor(R.color.aeria_fg))
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
                minWidth = dp(40f)
                look()
            }
            buttons += t to active
            tools.addView(t)
        }
        fun gap() = tools.addView(View(this).apply { setBackgroundColor(getColor(R.color.aeria_stroke)) },
            LinearLayout.LayoutParams(dp(1f), dp(22f)).apply { setMargins(dp(4f), 0, dp(4f), 0) })
        tool("B", { has(NoteText.BOLD) }, { toggle(NoteText.BOLD) }) { typeface = Typeface.DEFAULT_BOLD }
        tool("I", { has(NoteText.ITALIC) }, { toggle(NoteText.ITALIC) }) { setTypeface(typeface, Typeface.ITALIC) }
        tool("U", { has(NoteText.UNDER) }, { toggle(NoteText.UNDER) }) { paintFlags = paintFlags or Paint.UNDERLINE_TEXT_FLAG }
        tool("S", { has(NoteText.STRIKE) }, { toggle(NoteText.STRIKE) }) { paintFlags = paintFlags or Paint.STRIKE_THRU_TEXT_FLAG }
        tool(android.text.SpannableString(" A ").apply { setSpan(BackgroundColorSpan(0x99FFD65A.toInt()), 0, 3, 0) },
            { has(NoteText.MARK) }, { toggle(NoteText.MARK) })
        gap()
        tool("H1", { kindAt() == "# " }, { paragraph("# ") }) { typeface = Typeface.DEFAULT_BOLD }
        tool("H2", { kindAt() == "## " }, { paragraph("## ") }) { typeface = Typeface.DEFAULT_BOLD; setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f) }
        gap()
        tool("•", { kindAt() == "• " }, { paragraph("• ") })
        tool("1.", { kindAt()?.firstOrNull()?.isDigit() == true }, { paragraph("1. ") })
        tool("☐", { kindAt()?.let { it == "☐ " || it == "☑ " } == true }, { paragraph("☐ ") })
        tool("❝", { kindAt() == "> " }, { paragraph("> ") })
        gap()
        tool("⌫", { false }, { clear() }) { setTextColor(getColor(R.color.aeria_fg2)) }
        root.addView(HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            background = AeriaStyle.glass(this@NoteActivity, 20f)
            clipToOutline = true
            addView(tools)
        }, LinearLayout.LayoutParams(Ui.MATCH, Ui.WRAP).apply { setMargins(dp(12f), dp(4f), dp(12f), dp(10f)) })
        body.addTextChangedListener(watcher)
        // Toucher une case la coche ou la décoche.
        body.setOnTouchListener { _, ev ->
            if (ev.action == MotionEvent.ACTION_UP) {
                val off = body.getOffsetForPosition(ev.x, ev.y)
                val t = body.text
                val start = t.lastIndexOf('\n', off - 1) + 1
                if (off - start <= 1 && start < t.length && (t[start] == '☐' || t[start] == '☑')) {
                    t.replace(start, start + 1, if (t[start] == '☐') "☑" else "☐")
                    return@setOnTouchListener true
                }
            }
            false
        }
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

    private fun plain(hint: String, size: Float, bold: Boolean = false) = EditText(this).also { style(it, hint, size, bold) }

    private fun style(e: EditText, hint: String, size: Float, bold: Boolean = false) = e.apply {
        this.hint = hint
        Ui.cursor(this)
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
        val doc = NoteText.toStyled(n.optString("html"))
        origHtml = NoteText.toHtml(doc)
        folder = n.optString("folder")
        origFolder = folder
        theme = n.optString("theme").ifBlank { "verre" }
        origTheme = theme
        title.setText(origTitle)
        loading = true
        body.setText(doc.text)
        masks = doc.style.copyOf(doc.text.length)
        loading = false
        render()
        showFolder()
        showTheme()
    }

    private fun folders() = AeriaSync.load(this, "noteFolders").let { a -> (0 until a.length()).mapNotNull { a.optJSONObject(it) } }

    private fun showFolder() {
        val name = folders().firstOrNull { it.optString("id") == folder }?.optString("name")
        folderBtn.removeAllViews()
        folderBtn.addView(Ui.chip(this, name?.takeIf { it.isNotBlank() }?.let { if (it.length > 16) it.take(15) + "…" else it } ?: "Ranger", false, R.drawable.l_folder) { chooseFolder() }
            .apply { minimumHeight = dp(42f) })
    }

    private fun chooseFolder() {
        val fs = folders().sortedBy { it.optString("name").lowercase() }
        fun pick(to: String) { folder = to; showFolder() }
        Sheet.menu(this, "Ranger dans…", listOf(Sheet.Item("Aucun dossier", if (folder.isEmpty()) R.drawable.l_check else R.drawable.l_x) { pick("") }) + fs.map { f ->
            val to = f.optString("id")
            Sheet.Item(f.optString("name").ifBlank { "Sans nom" }, if (to == folder) R.drawable.l_check else R.drawable.l_folder) { pick(to) }
        })
    }

    // ---- Mise en forme ----

    private val watcher = object : TextWatcher {
        override fun beforeTextChanged(t: CharSequence, start: Int, count: Int, after: Int) {}
        override fun onTextChanged(t: CharSequence, start: Int, before: Int, count: Int) {
            if (loading) return
            val old = masks
            // Le texte tapé prend le style choisi, sinon celui du texte remplacé, sinon celui d'avant.
            val ins = when {
                pen != null && start == penAt -> pen!!
                before > 0 -> old.getOrElse(start) { 0 }
                else -> old.getOrElse(start - 1) { 0 }
            }
            val m = IntArray((old.size - before + count).coerceAtLeast(0))
            old.copyInto(m, 0, 0, start.coerceAtMost(old.size))
            m.fill(ins, start, (start + count).coerceAtMost(m.size))
            if (start + before < old.size) old.copyInto(m, start + count, start + before, old.size)
            masks = m
            if (count > 0) pen = null
            newline = if (before == 0 && count == 1 && t[start] == '\n') start else -1
        }
        override fun afterTextChanged(e: Editable) {
            if (loading) return
            if (masks.size != e.length) masks = masks.copyOf(e.length)
            if (!fixing) {
                fixing = true
                try { shortcuts(e) } finally { fixing = false }
            }
            render()
            refreshTools()
        }
    }

    /** Raccourcis du dock : « - » et « * » → puce, « [] » → case ; Entrée continue la liste (ou la termine sur un élément vide). */
    private fun shortcuts(e: Editable) {
        val nl = newline
        newline = -1
        val (start, _) = line()
        for ((from, to) in listOf("- " to "• ", "* " to "• ", "[] " to "☐ ", "[ ] " to "☐ ", "[x] " to "☑ ")) {
            if (e.length >= start + from.length && e.substring(start, start + from.length) == from) {
                e.replace(start, start + from.length, to)
                return
            }
        }
        if (nl < 0) return
        val prevStart = e.lastIndexOf('\n', nl - 1) + 1
        val prev = e.substring(prevStart, nl)
        val p = NoteText.prefixLength(prev)
        val marker = prev.take(p)
        val next = when {
            marker == "• " || marker == "☐ " || marker == "☑ " -> if (marker == "• ") "• " else "☐ "
            marker.firstOrNull()?.isDigit() == true -> "${(marker.trim().removeSuffix(".").toIntOrNull() ?: 0) + 1}. "
            else -> return
        }
        if (prev.length == p) e.delete(prevStart, nl + 1) // élément vide : fin de la liste
        else e.insert(nl + 1, next)
    }

    /** Applique le style aux caractères et le décor aux paragraphes (titres, case cochée, marqueurs estompés). */
    private fun render() {
        val e = body.text
        val n = e.length
        for (cls in inline.map { it.second } + listOf(Big::class.java, Heavy::class.java, Tint::class.java, Done::class.java))
            e.getSpans(0, n, cls).forEach { e.removeSpan(it) }
        for ((bit, _) in inline) {
            var i = 0
            while (i < n) {
                if (masks.getOrElse(i) { 0 } and bit == 0) { i++; continue }
                var j = i
                while (j < n && masks.getOrElse(j) { 0 } and bit != 0 && e[j] != '\n') j++
                if (j > i) e.setSpan(make(bit), i, j, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE) else j++
                i = j
            }
        }
        val dim = getColor(R.color.aeria_fg3)
        var a = 0
        while (a <= n) {
            val b = e.indexOf('\n', a).let { if (it < 0) n else it }
            val line = e.substring(a, b)
            val p = NoteText.prefixLength(line)
            fun span(x: Any, from: Int = a + p) { if (b > from) e.setSpan(x, from, b, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE) }
            when {
                line.startsWith("## ") -> { span(Big(1.25f)); span(Heavy()) }
                line.startsWith("# ") -> { span(Big(1.6f)); span(Heavy()) }
                line.startsWith("> ") -> span(Tint(getColor(R.color.aeria_fg2)))
                line.startsWith("☑ ") -> { span(Done()); span(Tint(dim)) }
            }
            if (p > 0) {
                val head = line.startsWith("#") || line.startsWith(">")
                e.setSpan(Tint(if (head) dim else AeriaStyle.accent(this)), a, a + p, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            }
            a = b + 1
        }
    }

    private fun selectionMoved(a: Int, b: Int) {
        if (a != penAt || b != a) pen = null
        if (buttons.isNotEmpty()) refreshTools()
    }

    private fun refreshTools() {
        val on = AeriaStyle.accent(this)
        for ((t, active) in buttons) {
            t.background = if (active()) GradientDrawable().apply {
                cornerRadius = dp(8f).toFloat()
                setColor((on and 0x00FFFFFF) or 0x33000000)
            } else null
        }
    }

    /** Le style est actif sur toute la sélection, ou (sans sélection) pour le texte qu'on va taper. */
    private fun has(bit: Int): Boolean {
        val s = body.selectionStart.coerceAtLeast(0)
        val e = body.selectionEnd.coerceAtLeast(0)
        if (s == e) return (pen ?: masks.getOrElse(s - 1) { 0 }) and bit != 0
        return (s until e).filter { body.text[it] != '\n' }.all { masks.getOrElse(it) { 0 } and bit != 0 }
    }

    private fun toggle(bit: Int) {
        val s = body.selectionStart.coerceAtLeast(0)
        val e = body.selectionEnd.coerceAtLeast(0)
        val on = !has(bit)
        if (s == e) {
            pen = (pen ?: masks.getOrElse(s - 1) { 0 }).let { if (on) it or bit else it and bit.inv() }
            penAt = s
        } else {
            for (i in s until e) masks[i] = if (on) masks[i] or bit else masks[i] and bit.inv()
            render()
        }
        body.requestFocus()
    }

    /** Effacer la mise en forme : style des caractères, titres et citations (les listes restent), comme le dock. */
    private fun clear() {
        val s = body.selectionStart.coerceAtLeast(0)
        val e = body.selectionEnd.coerceAtLeast(0)
        if (s == e) { pen = 0; penAt = s }
        for (i in s until e) masks[i] = 0
        for ((a, _) in lines().reversed()) {
            val l = body.text.substring(a, body.text.indexOf('\n', a).let { if (it < 0) body.text.length else it })
            if (l.startsWith("#") || l.startsWith("> ")) body.text.delete(a, a + NoteText.prefixLength(l))
        }
        render()
        body.requestFocus()
    }

    /** Ligne du curseur : début et fin. */
    private fun line(): Pair<Int, Int> {
        val t = body.text.toString()
        val at = body.selectionStart.coerceIn(0, t.length)
        val start = t.lastIndexOf('\n', at - 1) + 1
        val end = t.indexOf('\n', at).let { if (it < 0) t.length else it }
        return start to end
    }

    /** Lignes touchées par la sélection : début et fin de chacune. */
    private fun lines(): List<Pair<Int, Int>> {
        val t = body.text.toString()
        val s = body.selectionStart.coerceIn(0, t.length)
        val e = body.selectionEnd.coerceIn(s, t.length)
        val out = mutableListOf<Pair<Int, Int>>()
        var a = t.lastIndexOf('\n', s - 1) + 1
        while (true) {
            val b = t.indexOf('\n', a).let { if (it < 0) t.length else it }
            out += a to b
            if (b >= e || b >= t.length) break
            a = b + 1
        }
        return out
    }

    /** Marqueur de la ligne du curseur (« # », « • »…), null pour un paragraphe simple. */
    private fun kindAt(): String? {
        val (a, b) = line()
        val l = body.text.substring(a, b)
        return l.take(NoteText.prefixLength(l)).ifEmpty { null }
    }

    /** Met les lignes sélectionnées dans ce type de paragraphe, ou les remet en paragraphe simple s'il y est déjà. */
    private fun paragraph(p: String) {
        val ls = lines()
        val same = { l: String -> val m = l.take(NoteText.prefixLength(l)); if (p == "1. ") m.firstOrNull()?.isDigit() == true else if (p == "☐ ") m == "☐ " || m == "☑ " else m == p }
        val off = ls.all { (a, b) -> same(body.text.substring(a, b)) }
        var shift = 0
        val selS = body.selectionStart
        for ((k, ab) in ls.withIndex()) {
            val a = ab.first + shift
            val l = body.text.substring(a, ab.second + shift)
            val old = NoteText.prefixLength(l)
            val new = if (off) "" else if (p == "1. ") "${k + 1}. " else p
            body.text.replace(a, a + old, new)
            shift += new.length - old
        }
        val first = ls.first().first
        if (ls.size == 1) body.setSelection((selS + shift).coerceIn(first, body.text.length))
        else body.setSelection(first, (ls.last().second + shift).coerceIn(first, body.text.length))
        body.requestFocus()
    }

    // ---- Thème de fond (les 8 du dock) ----

    /** Deux halos aux couleurs du thème, en haut à gauche et en bas à droite, comme dans le dock. */
    private fun showTheme() {
        root.background = LayerDrawable(arrayOf(ColorDrawable(AeriaStyle.solid(this)), NoteThemes.Halos(NoteThemes.of(theme), 0f)))
    }

    /** Les fonds se choisissent en les voyant ; la note change derrière la feuille. */
    private fun chooseTheme() {
        Sheet.open(this, "Fond de la note") { body, close ->
            for (four in NoteThemes.ALL.chunked(4)) body.addView(LinearLayout(this).apply {
                layoutParams = Ui.params(this@NoteActivity, top = 14f)
                for (t in four) addView(LinearLayout(this@NoteActivity).apply {
                    orientation = LinearLayout.VERTICAL
                    gravity = Gravity.CENTER_HORIZONTAL
                    addView(View(this@NoteActivity).apply {
                        background = LayerDrawable(arrayOf(
                            AeriaStyle.round(this@NoteActivity, getColor(R.color.aeria_hover), 16f, if (t.id == theme) AeriaStyle.accent(this@NoteActivity) else getColor(R.color.aeria_stroke)),
                            NoteThemes.Halos(t, dp(16f).toFloat(), 1.8f, 0.9f)))
                    }, LinearLayout.LayoutParams(dp(62f), dp(62f)))
                    addView(Ui.text(this@NoteActivity, t.name, 12.5f, if (t.id == theme) 0 else 1, bold = t.id == theme).apply { setPadding(0, dp(6f), 0, 0) }, LinearLayout.LayoutParams(Ui.WRAP, Ui.WRAP))
                    Ui.press(this)
                    setOnClickListener { theme = t.id; showTheme(); close() }
                }, LinearLayout.LayoutParams(0, Ui.WRAP, 1f))
            })
        }
    }

    private fun styled() = NoteText.Styled(body.text.toString(), masks.copyOf(body.text.length))

    private fun dirty() = title.text.toString() != origTitle || NoteText.toHtml(styled()) != origHtml || folder != origFolder || theme != origTheme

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
        val html = NoteText.toHtml(styled())
        if (html != origHtml) n.put("html", html)
        n.put("folder", folder).put("theme", theme).put("updated", System.currentTimeMillis())
        AeriaSync.save(this, "notes", a)
        origTitle = title.text.toString(); origHtml = html; origFolder = folder; origTheme = theme
    }

    private fun confirmDelete() {
        Sheet.confirm(this, "Supprimer cette note ?", "Elle disparaît aussi de tes autres appareils.", "Supprimer", danger = true) {
            val a = AeriaSync.load(this, "notes")
            (0 until a.length()).firstOrNull { a.optJSONObject(it)?.optString("id") == id }?.let { a.remove(it) }
            AeriaSync.save(this, "notes", a)
            deleted = true
            finish()
        }
    }

    /** Changement venu d'un autre appareil : on recharge si rien n'est en cours ici ; note supprimée → on ferme. */
    private val refresh: () -> Unit = {
        val n = note()
        if (n == null) { deleted = true; finish() }
        else if (!dirty()) load(n)
        else { showFolder(); showTheme() }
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

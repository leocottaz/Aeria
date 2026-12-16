package fr.aeria.assistant

/**
 * Notes du dock (HTML de `src/note.rs`) ↔ texte modifiable sur le téléphone, une ligne par paragraphe :
 * « # » titre, « ## » sous-titre, « > » citation, « • » puce, « 1. » liste numérotée, « ☐ »/« ☑ » case à cocher.
 * Gras, italique, souligné, barré et surligné sont gardés caractère par caractère ([Styled]), comme dans le dock.
 */
object NoteText {
    const val BOLD = 1
    const val ITALIC = 2
    const val UNDER = 4
    const val STRIKE = 8
    const val MARK = 16

    /** Texte et style de chaque caractère (masque BOLD | ITALIC…). */
    class Styled(val text: String, val style: IntArray) {
        constructor(text: String) : this(text, IntArray(text.length))
    }

    private enum class Kind { P, H1, H2, QUOTE, UL, OL, CHECK, DONE }

    private val INLINE = Regex("<(b|i|u|s|mark|strong|em)[ >]", RegexOption.IGNORE_CASE)

    /** La note a une mise en forme dans le texte. */
    fun rich(html: String) = INLINE.containsMatchIn(html)

    private fun decode(s: String) = s.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">")
        .replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'").replace("&amp;", "&")

    private fun bit(tag: String) = when (tag) {
        "b", "strong" -> BOLD
        "i", "em" -> ITALIC
        "u" -> UNDER
        "s", "strike", "del" -> STRIKE
        "mark" -> MARK
        else -> 0
    }

    /** HTML → lignes de texte, sans le style. */
    fun toText(html: String): String = toStyled(html).text

    /** HTML → lignes de texte avec le style de chaque caractère. */
    fun toStyled(html: String): Styled {
        val lines = mutableListOf<Pair<StringBuilder, MutableList<Int>>>()
        val list = ArrayDeque<String>() // "ul", "ol", "check"
        val open = IntArray(5)
        fun mask() = (0 until 5).fold(0) { m, b -> if (open[b] > 0) m or (1 shl b) else m }
        var n = 0
        var cur: Pair<StringBuilder, MutableList<Int>>? = null
        fun start(prefix: String) = (StringBuilder(prefix) to MutableList(prefix.length) { 0 }).also { cur = it }
        fun flush() {
            cur?.let { lines += it }
            cur = null
        }
        fun add(text: String) {
            val c = cur ?: start("")
            val t = decode(text.replace("\n", ""))
            val m = mask()
            c.first.append(t)
            repeat(t.length) { c.second += m }
        }
        val tag = Regex("<(/?)([a-zA-Z0-9]+)([^>]*)>")
        var i = 0
        for (mt in tag.findAll(html)) {
            val text = html.substring(i, mt.range.first)
            i = mt.range.last + 1
            if (text.isNotEmpty()) add(text)
            val close = mt.groupValues[1] == "/"
            val name = mt.groupValues[2].lowercase()
            val attrs = mt.groupValues[3]
            val b = bit(name)
            if (b != 0) {
                val k = Integer.numberOfTrailingZeros(b)
                open[k] = if (close) maxOf(0, open[k] - 1) else open[k] + 1
                continue
            }
            when (name) {
                "ul", "ol" -> if (close) { if (list.isNotEmpty()) list.removeLast() } else {
                    list.addLast(if (name == "ol") "ol" else if ("data-check" in attrs) "check" else "ul"); n = 0
                }
                "p", "div", "h1", "h2", "h3", "blockquote", "li" -> {
                    flush()
                    if (!close) start(when (name) {
                        "h1" -> "# "
                        "h2", "h3" -> "## "
                        "blockquote" -> "> "
                        "li" -> when (list.lastOrNull()) {
                            "ol" -> "${++n}. "
                            "check" -> if ("done" in attrs) "☑ " else "☐ "
                            else -> "• "
                        }
                        else -> ""
                    })
                }
                // Retour à la ligne dans un paragraphe : une ligne de plus (« <br> » final = paragraphe vide).
                "br" -> { val c = cur ?: start(""); c.first.append('\n'); c.second += 0 }
            }
        }
        if (i < html.length) add(html.substring(i))
        flush()
        val sb = StringBuilder()
        val st = mutableListOf<Int>()
        for ((j, l) in lines.withIndex()) {
            var t = l.first.toString()
            var m = l.second.toList()
            if (t.endsWith("\n")) { t = t.dropLast(1); m = m.dropLast(1) }
            if (j > 0) { sb.append('\n'); st += 0 }
            sb.append(t); st += m
        }
        return Styled(sb.toString(), st.toIntArray())
    }

    private fun kind(line: String): Pair<Kind, String> = when {
        line.startsWith("## ") -> Kind.H2 to line.drop(3)
        line.startsWith("# ") -> Kind.H1 to line.drop(2)
        line.startsWith("> ") -> Kind.QUOTE to line.drop(2)
        line.startsWith("• ") || line.startsWith("- ") -> Kind.UL to line.drop(2)
        line.startsWith("☐ ") -> Kind.CHECK to line.drop(2)
        line.startsWith("☑ ") -> Kind.DONE to line.drop(2)
        Regex("^\\d+\\. ").containsMatchIn(line) -> Kind.OL to line.substringAfter(". ")
        else -> Kind.P to line
    }

    /** Texte d'un paragraphe en HTML, comme `inline` du dock (balises dans le même ordre, espaces fusionnables → insécables). */
    private fun inline(t: String, style: List<Int>): String {
        val tags = listOf(MARK to "mark", BOLD to "b", ITALIC to "i", UNDER to "u", STRIKE to "s")
        val sb = StringBuilder()
        var j = 0
        while (j < t.length) {
            val m = style.getOrElse(j) { 0 }
            var end = j
            while (end < t.length && style.getOrElse(end) { 0 } == m) end++
            val on = tags.filter { m and it.first != 0 }
            on.forEach { sb.append("<${it.second}>") }
            for (k in j until end) {
                val ch = t[k]
                val lost = ch == ' ' && (k == 0 || t[k - 1] == ' ' || k == t.length - 1)
                when {
                    lost -> sb.append("&nbsp;")
                    ch == '&' -> sb.append("&amp;")
                    ch == '<' -> sb.append("&lt;")
                    ch == '>' -> sb.append("&gt;")
                    else -> sb.append(ch)
                }
            }
            on.reversed().forEach { sb.append("</${it.second}>") }
            j = end
        }
        if (t.isEmpty()) sb.append("<br>")
        return sb.toString()
    }

    /** Lignes de texte → HTML des notes (sans style). */
    fun toHtml(text: String): String = toHtml(Styled(text))

    /** Lignes de texte avec style → HTML des notes. */
    fun toHtml(doc: Styled): String {
        var at = 0
        val blocks = doc.text.split('\n').map { raw ->
            val line = raw.trimEnd('\r')
            val style = (at until at + line.length).map { doc.style.getOrElse(it) { 0 } }
            at += raw.length + 1
            val (k, t) = kind(line)
            Triple(k, t, style.drop(line.length - t.length))
        }
        val sb = StringBuilder()
        fun group(k: Kind) = when (k) { Kind.UL -> "ul"; Kind.OL -> "ol"; Kind.CHECK, Kind.DONE -> "check"; else -> null }
        for ((i, b) in blocks.withIndex()) {
            val (k, t, st) = b
            val g = group(k)
            val before = i > 0 && group(blocks[i - 1].first) == g
            val after = i + 1 < blocks.size && group(blocks[i + 1].first) == g
            if (g != null && !before) sb.append(if (g == "check") "<ul data-check=\"\">" else "<$g>")
            val body = inline(t, st)
            sb.append(when (k) {
                Kind.P -> "<p>$body</p>"
                Kind.H1 -> "<h1>$body</h1>"
                Kind.H2 -> "<h2>$body</h2>"
                Kind.QUOTE -> "<blockquote>$body</blockquote>"
                Kind.DONE -> "<li class=\"done\">$body</li>"
                else -> "<li>$body</li>"
            })
            if (g != null && !after) sb.append(if (g == "check") "</ul>" else "</$g>")
        }
        return sb.toString()
    }

    /** Longueur du marqueur de paragraphe en début de ligne (« # », « • », « 1. »…), 0 sinon. */
    fun prefixLength(line: String): Int = line.length - kind(line).second.length

    /** Aperçu : premières lignes non vides. */
    fun preview(html: String, lines: Int = 2) =
        toText(html).lines().map { it.trim() }.filter { it.isNotEmpty() }.take(lines).joinToString("\n")
}

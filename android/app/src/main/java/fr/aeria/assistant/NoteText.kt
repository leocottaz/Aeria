package fr.aeria.assistant

/**
 * Notes du dock (HTML de `src/note.rs`) ↔ texte modifiable sur le téléphone, une ligne par paragraphe :
 * « # » titre, « ## » sous-titre, « > » citation, « • » puce, « 1. » liste numérotée, « ☐ »/« ☑ » case à cocher.
 * Gras, italique, souligné, barré et surligné ne passent pas : ils sont perdus si on modifie la note ici.
 */
object NoteText {
    private enum class Kind { P, H1, H2, QUOTE, UL, OL, CHECK, DONE }

    private val INLINE = Regex("<(b|i|u|s|mark|strong|em)[ >]", RegexOption.IGNORE_CASE)

    /** La note a une mise en forme dans le texte, perdue si on la modifie ici. */
    fun rich(html: String) = INLINE.containsMatchIn(html)

    private fun decode(s: String) = s.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">")
        .replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'").replace("&amp;", "&")

    /** HTML → lignes de texte. */
    fun toText(html: String): String {
        val out = mutableListOf<String>()
        val list = ArrayDeque<String>() // "ul", "ol", "check"
        var n = 0
        var cur: StringBuilder? = null
        var prefix = ""
        fun flush() {
            cur?.let { out += prefix + decode(it.toString()).trimEnd('\n') }
            cur = null
        }
        val tag = Regex("<(/?)([a-zA-Z0-9]+)([^>]*)>")
        var i = 0
        for (m in tag.findAll(html)) {
            val text = html.substring(i, m.range.first)
            i = m.range.last + 1
            if (text.isNotEmpty()) (cur ?: StringBuilder().also { cur = it; prefix = "" }).append(text.replace("\n", ""))
            val close = m.groupValues[1] == "/"
            val name = m.groupValues[2].lowercase()
            val attrs = m.groupValues[3]
            when (name) {
                "ul", "ol" -> if (close) { if (list.isNotEmpty()) list.removeLast() } else {
                    list.addLast(if (name == "ol") "ol" else if ("data-check" in attrs) "check" else "ul"); n = 0
                }
                "p", "div", "h1", "h2", "h3", "blockquote", "li" -> {
                    flush()
                    if (!close) {
                        cur = StringBuilder()
                        prefix = when (name) {
                            "h1" -> "# "
                            "h2", "h3" -> "## "
                            "blockquote" -> "> "
                            "li" -> when (list.lastOrNull()) {
                                "ol" -> "${++n}. "
                                "check" -> if ("done" in attrs) "☑ " else "☐ "
                                else -> "• "
                            }
                            else -> ""
                        }
                    }
                }
                "br" -> cur?.append('\n')
            }
        }
        if (i < html.length) (cur ?: StringBuilder().also { cur = it; prefix = "" }).append(html.substring(i))
        flush()
        // Un « <br> » final marque un paragraphe vide ; les retours à la ligne internes deviennent des lignes.
        return out.joinToString("\n") { it.removeSuffix("\n") }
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

    /** Texte d'un paragraphe en HTML, comme `inline` du dock (espaces fusionnables → insécables). */
    private fun inline(t: String): String {
        val sb = StringBuilder()
        for ((j, ch) in t.withIndex()) {
            val lost = ch == ' ' && (j == 0 || t[j - 1] == ' ' || j == t.length - 1)
            when {
                lost -> sb.append("&nbsp;")
                ch == '&' -> sb.append("&amp;")
                ch == '<' -> sb.append("&lt;")
                ch == '>' -> sb.append("&gt;")
                else -> sb.append(ch)
            }
        }
        if (t.isEmpty()) sb.append("<br>")
        return sb.toString()
    }

    /** Lignes de texte → HTML des notes. */
    fun toHtml(text: String): String {
        val blocks = text.split('\n').map { kind(it.trimEnd('\r')) }
        val sb = StringBuilder()
        fun group(k: Kind) = when (k) { Kind.UL -> "ul"; Kind.OL -> "ol"; Kind.CHECK, Kind.DONE -> "check"; else -> null }
        for ((i, b) in blocks.withIndex()) {
            val (k, t) = b
            val g = group(k)
            val before = i > 0 && group(blocks[i - 1].first) == g
            val after = i + 1 < blocks.size && group(blocks[i + 1].first) == g
            if (g != null && !before) sb.append(if (g == "check") "<ul data-check=\"\">" else "<$g>")
            sb.append(when (k) {
                Kind.P -> "<p>${inline(t)}</p>"
                Kind.H1 -> "<h1>${inline(t)}</h1>"
                Kind.H2 -> "<h2>${inline(t)}</h2>"
                Kind.QUOTE -> "<blockquote>${inline(t)}</blockquote>"
                Kind.DONE -> "<li class=\"done\">${inline(t)}</li>"
                else -> "<li>${inline(t)}</li>"
            })
            if (g != null && !after) sb.append(if (g == "check") "</ul>" else "</$g>")
        }
        return sb.toString()
    }

    /** Aperçu : premières lignes non vides. */
    fun preview(html: String, lines: Int = 2) =
        toText(html).lines().map { it.trim() }.filter { it.isNotEmpty() }.take(lines).joinToString("\n")
}

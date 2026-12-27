package fr.aeria.assistant

/**
 * Notes du dock (HTML) ↔ texte modifiable sur le téléphone, une ligne par paragraphe : « # » titre, « ## » sous-titre,
 * « > » citation, « • » puce, « 1. » liste numérotée, « ☐ »/« ☑ » case à cocher. Gras, italique, souligné, barré et
 * surligné sont gardés caractère par caractère ([Styled]). Les conversions sont celles du dock (`core/src/note.rs`).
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

    /** HTML → lignes de texte, sans le style. */
    fun toText(html: String): String = toStyled(html).text

    /** HTML → lignes de texte avec le style de chaque caractère. */
    fun toStyled(html: String): Styled {
        val b = Core.noteLines(html)
        val n = b.size / 3
        return Styled(String(b, 0, 2 * n, Charsets.UTF_16LE), IntArray(n) { b[2 * n + it].toInt() })
    }

    /** Lignes de texte → HTML des notes (sans style). */
    fun toHtml(text: String): String = toHtml(Styled(text))

    /** Lignes de texte avec style → HTML des notes. */
    fun toHtml(doc: Styled): String = Core.noteHtml(doc.text, ByteArray(doc.style.size) { doc.style[it].toByte() })

    /** Longueur du marqueur de paragraphe en début de ligne (« # », « • », « 1. »…), 0 sinon. */
    fun prefixLength(line: String): Int = Core.noteMarker(line)

    /** Aperçu : premières lignes non vides. */
    fun preview(html: String, lines: Int = 2) =
        toText(html).lines().map { it.trim() }.filter { it.isNotEmpty() }.take(lines).joinToString("\n")
}

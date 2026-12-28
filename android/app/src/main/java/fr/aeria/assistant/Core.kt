package fr.aeria.assistant

/**
 * Règles communes au dock, au relais et au téléphone, écrites en Rust une seule fois (`core/`) : ce fichier ne fait que
 * les appeler (`android/bridge/`). Tout passe en octets UTF-8 : les chaînes de JNI abîment les emojis.
 */
object Core {
    init { System.loadLibrary("aeria_bridge") }

    private fun String.b() = toByteArray()
    private fun ByteArray.s() = String(this)

    // ------------------------------------------------------------ synchro (listes et registre en JSON)

    /** Listes synchronisées gardées sur le téléphone. */
    val LISTS: List<String> by lazy { lists().s().split(',') }

    /** Ce registre vient d'une version d'avant `core/` : le passer par `upgrade` avant tout. */
    fun outdated(ledger: String) = outdated(ledger.b())
    /** Reprend un ancien registre ; `lists` : `{"todos": […], "settings": {…}, …}`. Rien n'est à renvoyer. */
    fun upgrade(ledger: String, lists: String) = upgrade(ledger.b(), lists.b()).s()
    /** Registre après une modification faite ici ; `null` si rien n'a changé. */
    fun diff(ledger: String, kind: String, list: String, now: Long, auto: Boolean = false) = diff(ledger.b(), kind.b(), list.b(), now, auto)?.s()
    /** Prochain envoi : `{"blob": …, "changes": […]}`, à rendre à `sent` une fois reçu ; `null` s'il n'y en a pas. */
    fun next(ledger: String, key: ByteArray, space: String) = next(ledger.b(), key, space.b())?.s()
    fun sent(ledger: String, done: String) = sent(ledger.b(), done.b()).s()
    /** Réponse du serveur → `{"ledger": …, "changes": {"todos": […]}, "lost": n}`, avec ce qui l'emporte. */
    fun receive(ledger: String, key: ByteArray, space: String, reply: String) = receive(ledger.b(), key, space.b(), reply.b()).s()
    /** Applique à une liste (ou aux réglages) les changements rendus par `receive`. */
    fun apply(kind: String, list: String, changes: String) = apply(kind.b(), list.b(), changes.b()).s()

    // ------------------------------------------------------------ compte et chiffrement

    /** Adresse telle qu'elle désigne le compte. */
    fun email(typed: String) = email(typed.b()).s()

    /**
     * Du mot de passe d'un compte : la preuve de connexion (hexadécimal, seule envoyée) et la clé de chiffrement
     * (32 octets, gardée sur l'appareil). Le serveur ne voit jamais le mot de passe.
     */
    fun derive(email: String, password: String): Pair<String, ByteArray> {
        val b = derive(email.b(), password.b())
        return String(b, 0, 64) to b.copyOfRange(64, 96)
    }

    /** Chiffre un morceau : il ne se rouvre qu'avec la même donnée associée (`partAad`, `directAad`). */
    fun seal(key: ByteArray, aad: String, plain: ByteArray) = seal(key, aad.b(), plain)
    /** `null` : illisible. */
    fun open(key: ByteArray, aad: String, raw: ByteArray) = open(key, aad.b(), raw)

    // ------------------------------------------------------------ fichiers

    /** Nom sans chemin ni caractère piégé, utilisable partout. */
    fun safeName(name: String) = safeName(name.b()).s()
    /** Donnée associée d'un morceau gardé par le relais, puis d'un morceau passé en direct. */
    fun partAad(space: String, id: String, n: Int) = partAad(space.b(), id.b(), n).s()
    fun directAad(id: String, n: Int) = directAad(id.b(), n).s()
    /** Morceaux d'un envoi, à plat : fichier, début, longueur, fichier… */
    @JvmStatic external fun parts(sizes: LongArray): LongArray

    // ------------------------------------------------------------ messages reçus

    /** Code de connexion annoncé par un message, prêt à coller ; `null` s'il n'y en a pas. */
    fun code(message: String) = code(message.b())?.s()

    // ------------------------------------------------------------ rappels et notes

    /** Prochaine échéance d'un rappel répété après `now`, à la même heure locale. */
    fun nextDue(due: Long, repeat: String, now: Long) = nextDue(due, repeat.b(), now)

    /** HTML → lignes en UTF-16LE, puis un octet de style par caractère (voir `NoteText`). */
    fun noteLines(html: String) = noteLines(html.b())
    fun noteHtml(lines: String, style: ByteArray) = noteHtml(lines.toByteArray(Charsets.UTF_16LE), style).s()
    fun noteMarker(line: String) = noteMarker(line.toByteArray(Charsets.UTF_16LE))

    // ------------------------------------------------------------ `android/bridge/src/lib.rs`

    @JvmStatic private external fun lists(): ByteArray
    @JvmStatic private external fun outdated(ledger: ByteArray): Boolean
    @JvmStatic private external fun upgrade(ledger: ByteArray, lists: ByteArray): ByteArray
    @JvmStatic private external fun diff(ledger: ByteArray, kind: ByteArray, list: ByteArray, now: Long, auto: Boolean): ByteArray?
    @JvmStatic private external fun next(ledger: ByteArray, key: ByteArray, space: ByteArray): ByteArray?
    @JvmStatic private external fun sent(ledger: ByteArray, done: ByteArray): ByteArray
    @JvmStatic private external fun receive(ledger: ByteArray, key: ByteArray, space: ByteArray, reply: ByteArray): ByteArray
    @JvmStatic private external fun apply(kind: ByteArray, list: ByteArray, changes: ByteArray): ByteArray
    @JvmStatic private external fun email(typed: ByteArray): ByteArray
    @JvmStatic private external fun derive(email: ByteArray, password: ByteArray): ByteArray
    @JvmStatic private external fun seal(key: ByteArray, aad: ByteArray, plain: ByteArray): ByteArray
    @JvmStatic private external fun open(key: ByteArray, aad: ByteArray, raw: ByteArray): ByteArray?
    @JvmStatic private external fun safeName(name: ByteArray): ByteArray
    @JvmStatic private external fun partAad(space: ByteArray, id: ByteArray, n: Int): ByteArray
    @JvmStatic private external fun directAad(id: ByteArray, n: Int): ByteArray
    @JvmStatic private external fun code(message: ByteArray): ByteArray?
    @JvmStatic private external fun nextDue(due: Long, repeat: ByteArray, now: Long): Long
    @JvmStatic private external fun noteLines(html: ByteArray): ByteArray
    @JvmStatic private external fun noteHtml(lines: ByteArray, style: ByteArray): ByteArray
    @JvmStatic private external fun noteMarker(line: ByteArray): Int
}

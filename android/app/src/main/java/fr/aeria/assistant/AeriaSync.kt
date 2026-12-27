package fr.aeria.assistant

import android.content.Context
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.util.Base64
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.concurrent.Executors
import javax.crypto.Cipher
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * Synchro avec le dock PC par le serveur relais : même format et mêmes règles que `src/sync.rs` et
 * `src/relay.rs` (le plus récent l'emporte, élément par élément ; une suppression laisse une pierre tombale).
 * Les données sont gardées dans des fichiers JSON comme sur PC (todos.json, notes.json…).
 */
object AeriaSync {
    private const val TAG = "Aeria"
    val LISTS = listOf("todos", "reminders", "notes", "noteFolders", "modes", "phoneChat", "phoneFiles", "pcFiles", "phoneLinks", PhoneBattery.LIST,
        PcOrders.LIST, PcOrders.PCS, Direct.LIST)
    private val SETTINGS = listOf("theme", "accent", "customInstr")

    const val HOST = "aeria.leocottaz.fr"

    class Account(val host: String, val space: String, val token: String, val key: ByteArray, val email: String)

    private val worker = Executors.newSingleThreadExecutor()
    private val main = Handler(Looper.getMainLooper())
    private val listeners = mutableListOf<() -> Unit>()
    @Volatile private var live = 0

    // ------------------------------------------------------------ compte

    private fun prefs(c: Context) = c.getSharedPreferences("sync", Context.MODE_PRIVATE)

    fun account(c: Context): Account? {
        val p = prefs(c)
        val key = p.getString("key", null)?.let { Base64.decode(it, Base64.DEFAULT) }
            ?: return null.also { Log.d(TAG, "account: aucun accès (clés : ${p.all.keys})") }
        return Account(p.getString("host", "")!!, p.getString("space", "")!!, p.getString("token", "")!!, key,
            p.getString("email", "")!!)
    }

    /** Nom donné au téléphone dans ses réglages (« Xiaomi 15 »), sinon le code de son modèle. */
    fun phoneName(c: Context): String =
        android.provider.Settings.Global.getString(c.contentResolver, android.provider.Settings.Global.DEVICE_NAME)?.trim()?.ifEmpty { null }
            ?: android.os.Build.MODEL ?: "téléphone"

    /** Accès retiré par le serveur (compte révoqué ou appareil retiré). */
    fun refused(c: Context) = prefs(c).getBoolean("refused", false)

    /**
     * Enregistre l'accès. `wipe` : un autre espace que l'actuel efface d'abord les données d'ici. `early` : ce qui
     * est ici est daté du tout début, la version du compte l'emporte (voir `sync_start` du dock).
     */
    private fun keep(c: Context, host: String, space: String, token: String, key: ByteArray, email: String,
                     wipe: Boolean, early: Boolean) {
        if (wipe && account(c)?.space != space) {
            for (k in LISTS + listOf("settings", "sync")) File(c.filesDir, "$k.json").delete()
        }
        if (account(c)?.space != space) File(c.filesDir, "sync.json").delete()
        // Nouvel accès par-dessus un autre (QR code) : l'ancien ne reste pas dans la liste des appareils.
        account(c)?.takeIf { it.token != token }?.let { LeaveJob.start(c, it) }
        LeaveJob.cancel(c, Account(host, space, token, key, email))
        prefs(c).edit().clear().putString("host", host).putString("space", space).putString("token", token)
            .putString("key", Base64.encodeToString(key, Base64.NO_WRAP)).putString("email", email).commit()
            .also { Log.i(TAG, "keep: accès enregistré ($it), espace ${space.take(4)}…") }
        synchronized(this) {
            val l = ledger(c)
            for (k in LISTS) l.diff(k, load(c, k), if (early) 1 else System.currentTimeMillis())
            write(c, "sync", l.json())
        }
        LinkService.kick()
    }

    /**
     * Crée un compte (`new`) ou s'y connecte. Le mot de passe ne part pas : seule la preuve qu'on en tire.
     * `done` reçoit `null` si c'est bon, sinon le message d'erreur (sur le fil principal).
     */
    fun join(c: Context, email: String, password: String, new: Boolean, done: (String?) -> Unit) {
        val app = c.applicationContext
        worker.execute {
            val err = try {
                val (auth, key) = Kdf.derive(email, password)
                val e = Kdf.normalize(email)
                val body = JSONObject().put("email", e).put("auth", auth).put("name", phoneName(app))
                val r = request(HOST, "", "POST", if (new) "/v1/accounts" else "/v1/login", body, 0)
                keep(app, HOST, r.getString("space"), r.getString("token"), key, e, wipe = false, early = !new)
                null
            } catch (e: Refused) {
                Log.w(TAG, "join refusé : ${e.message}")
                e.message
            } catch (e: Exception) {
                Log.w(TAG, "join échoué", e)
                e.message ?: "serveur injoignable"
            }
            main.post { done(err) }
            if (err == null) { exchange(app, 0); notifyChange(); filesSoon(app) }
        }
    }

    /** Lien `aeria://pair#…` du QR code affiché par le dock, lu sans rien changer ici ; `null` s'il est illisible. */
    fun invite(uri: Uri): Account? {
        val frag = uri.fragment ?: uri.encodedFragment ?: return null
        return try {
            val v = JSONObject(String(Base64.decode(frag, Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP)))
            val key = Base64.decode(v.getString("k"), Base64.DEFAULT)
            // N'importe quelle page web peut ouvrir ce lien : jamais un autre serveur que le nôtre.
            Account(v.getString("h"), v.getString("s"), v.getString("t"), key, "").takeIf { key.size == 32 && it.host == HOST }
        } catch (e: Exception) {
            Log.w(TAG, "lien de jumelage illisible", e)
            null
        }
    }

    /** Rejoint le compte d'un lien, une fois accepté à l'écran. Autre espace : on repart de zéro, tout viendra du serveur. */
    fun pair(c: Context, a: Account) = keep(c, a.host, a.space, a.token, a.key, "", wipe = true, early = true)

    /** « Se déconnecter » : l'accès est effacé d'ici tout de suite, et du serveur dès qu'il y a du réseau. */
    fun quit(c: Context) {
        val a = account(c) ?: return
        LeaveJob.start(c, a)
        forget(c)
    }

    /** Retire du compte l'appareil qui a ce jeton. Faux : à réessayer. */
    fun leave(host: String, token: String): Boolean = try {
        val list = request(host, token, "GET", "/v1/devices", null, 0).getJSONArray("devices")
        val me = (0 until list.length()).map { list.getJSONObject(it) }.first { it.optBoolean("self") }
        request(host, token, "DELETE", "/v1/devices/${me.getString("id")}", null, 0)
        true
    } catch (_: Refused) {
        // Jeton inconnu : déjà retiré.
        true
    } catch (e: Exception) {
        Log.w(TAG, "appareil non retiré du compte : ${e.message}")
        false
    }

    /** Efface l'accès d'ici seulement (le serveur l'a déjà refusé). */
    private fun forget(c: Context) {
        Log.w(TAG, "forget", Throwable("trace"))
        prefs(c).edit().clear().apply()
        File(c.filesDir, "sync.json").delete()
    }

    // ------------------------------------------------------------ données

    /** Réglage commun (thème, accent) reçu du PC. */
    fun setting(c: Context, name: String): String = loadObject(c, "settings").optString(name)

    @Synchronized
    fun load(c: Context, kind: String): JSONArray =
        try { JSONArray(File(c.filesDir, "$kind.json").readText()) } catch (_: Exception) { JSONArray() }

    private fun loadObject(c: Context, kind: String): JSONObject =
        try { JSONObject(File(c.filesDir, "$kind.json").readText()) } catch (_: Exception) { JSONObject() }

    private fun write(c: Context, kind: String, v: Any) {
        val tmp = File(c.filesDir, "$kind.json.tmp")
        tmp.writeText(v.toString())
        tmp.renameTo(File(c.filesDir, "$kind.json"))
    }

    /** Enregistre une liste modifiée ici : ses changements partent au serveur.
     *  `auto` : changement que personne n'a demandé (rappel qui sonne), qui garde la date de l'élément (`sync.rs`). */
    @Synchronized
    fun save(c: Context, kind: String, v: JSONArray, auto: Boolean = false) {
        write(c, kind, v)
        val l = ledger(c)
        if (l.diff(kind, v, System.currentTimeMillis(), auto) > 0) write(c, "sync", l.json())
        syncSoon(c)
    }

    /** Retire un élément d'une liste, sans perdre ce qu'un autre fil vient d'y changer. */
    @Synchronized
    fun remove(c: Context, kind: String, id: String) {
        val a = load(c, kind)
        for (i in a.length() - 1 downTo 0) if (a.optJSONObject(i)?.optString("id") == id) a.remove(i)
        save(c, kind, a)
    }

    /** Ajoute un élément à une liste, et retire ceux créés avant `old`. */
    @Synchronized
    fun add(c: Context, kind: String, item: JSONObject, old: Long) {
        val a = load(c, kind)
        for (i in a.length() - 1 downTo 0) if ((a.optJSONObject(i)?.optLong("created") ?: 0) < old) a.remove(i)
        save(c, kind, a.put(item))
    }

    fun uid(): String {
        val r = SecureRandom().nextInt(0x1000000)
        return java.lang.Long.toHexString(System.currentTimeMillis()) + String.format("%06x", r)
    }

    fun onChange(f: () -> Unit) { listeners += f }
    /** Prévient les écrans d'un changement fait ici hors de leur fil (réponse du modèle local…). */
    fun changed() = notifyChange()
    fun offChange(f: () -> Unit) { listeners -= f }

    // ------------------------------------------------------------ registre

    private fun print(v: Any?): String {
        if (v == null) return ""
        val d = MessageDigest.getInstance("SHA-256").digest(v.toString().toByteArray())
        return d.joinToString("") { "%02x".format(it) }.substring(0, 16)
    }

    private class Ledger(var seen: Long, val known: MutableMap<String, MutableMap<String, Pair<Long, String>>>,
                         val outbox: MutableList<JSONObject>) {

        fun items(kind: String, v: Any): List<Pair<String, Any>> {
            if (kind == "settings") {
                val o = v as? JSONObject ?: return emptyList()
                return SETTINGS.filter { o.has(it) }.map { it to JSONObject().put("v", o.get(it)) }
            }
            val a = v as? JSONArray ?: return emptyList()
            return (0 until a.length()).mapNotNull { i ->
                val o = a.optJSONObject(i) ?: return@mapNotNull null
                o.optString("id").takeIf { it.isNotEmpty() }?.let { it to o }
            }
        }

        fun diff(kind: String, v: Any, now: Long, auto: Boolean = false): Int {
            val k = known.getOrPut(kind) { mutableMapOf() }
            val found = mutableListOf<JSONObject>()
            val here = HashSet<String>()
            for ((id, item) in items(kind, v)) {
                val h = AeriaSync.print(item)
                here += id
                val old = k[id]
                if (old == null || old.second != h) {
                    // Automatique sur un élément connu : sa date + 1, pour ne pas l'emporter sur une suppression faite ailleurs.
                    val t = if (auto && old != null) old.first + 1 else maxOf(now, (old?.first ?: 0) + 1)
                    k[id] = t to h
                    found += change(kind, id, t, item)
                }
            }
            for ((id, e) in k.entries.toList()) {
                if (e.second.isNotEmpty() && id !in here) {
                    val t = maxOf(now, e.first + 1)
                    k[id] = t to ""
                    found += change(kind, id, t, null)
                }
            }
            outbox.removeAll { o -> found.any { it.getString("k") == o.getString("k") && it.getString("id") == o.getString("id") } }
            outbox += found
            return found.size
        }

        /** Le changement reçu l'emporte-t-il ? Si oui, il devient l'état connu. */
        fun accept(c: JSONObject): Boolean {
            val kind = c.getString("k"); val id = c.getString("id"); val t = c.getLong("t")
            val data = c.opt("d").takeIf { it != null && it != JSONObject.NULL }
            val h = AeriaSync.print(data)
            val k = known.getOrPut(kind) { mutableMapOf() }
            val old = k[id]
            val wins = if (old == null) data != null else t > old.first || (t == old.first && h > old.second)
            if (wins || (data == null && old == null)) {
                k[id] = t to h
                outbox.removeAll { it.getString("k") == kind && it.getString("id") == id && it.getLong("t") <= t }
            }
            return wins
        }

        fun json(): JSONObject {
            val k = JSONObject()
            for ((kind, ids) in known) {
                val o = JSONObject()
                for ((id, e) in ids) o.put(id, JSONArray().put(e.first).put(e.second))
                k.put(kind, o)
            }
            return JSONObject().put("seen", seen).put("known", k).put("outbox", JSONArray(outbox))
        }
    }

    private fun change(kind: String, id: String, t: Long, d: Any?) =
        JSONObject().put("k", kind).put("id", id).put("t", t).put("d", d ?: JSONObject.NULL)

    private fun ledger(c: Context): Ledger {
        val v = loadObject(c, "sync")
        val known = mutableMapOf<String, MutableMap<String, Pair<Long, String>>>()
        v.optJSONObject("known")?.let { k ->
            for (kind in k.keys()) {
                val ids = mutableMapOf<String, Pair<Long, String>>()
                val o = k.getJSONObject(kind)
                for (id in o.keys()) o.getJSONArray(id).let { ids[id] = it.getLong(0) to it.getString(1) }
                known[kind] = ids
            }
        }
        val out = v.optJSONArray("outbox") ?: JSONArray()
        return Ledger(v.optLong("seen"), known, (0 until out.length()).map { out.getJSONObject(it) }.toMutableList())
    }

    // ------------------------------------------------------------ chiffrement

    private fun seal(a: Account, plain: ByteArray): String = Base64.encodeToString(sealRaw(a, a.space, plain), Base64.NO_WRAP)

    private fun sealRaw(a: Account, aad: String, plain: ByteArray): ByteArray {
        val nonce = ByteArray(12).also { SecureRandom().nextBytes(it) }
        val c = Cipher.getInstance("ChaCha20-Poly1305")
        c.init(Cipher.ENCRYPT_MODE, SecretKeySpec(a.key, "ChaCha20"), IvParameterSpec(nonce))
        c.updateAAD(aad.toByteArray())
        return nonce + c.doFinal(plain)
    }

    private fun open(a: Account, blob: String): ByteArray? = openRaw(a, a.space, Base64.decode(blob, Base64.DEFAULT))

    private fun openRaw(a: Account, aad: String, raw: ByteArray): ByteArray? = try {
        val c = Cipher.getInstance("ChaCha20-Poly1305")
        c.init(Cipher.DECRYPT_MODE, SecretKeySpec(a.key, "ChaCha20"), IvParameterSpec(raw.copyOfRange(0, 12)))
        c.updateAAD(aad.toByteArray())
        c.doFinal(raw, 12, raw.size - 12)
    } catch (e: Exception) {
        Log.w(TAG, "bloc illisible", e)
        null
    }

    // ------------------------------------------------------------ réseau

    private class Refused(msg: String) : Exception(msg)

    private fun call(a: Account, method: String, path: String, body: JSONObject?, waitS: Int = 0, line: Line? = null): JSONObject =
        request(a.host, a.token, method, path, body, waitS, line)

    private fun request(host: String, token: String, method: String, path: String, body: JSONObject?, waitS: Int,
                        line: Line? = null): JSONObject {
        val con = URL("https://$host$path").openConnection() as HttpURLConnection
        line?.opened(con)
        con.requestMethod = method
        con.connectTimeout = 15_000
        con.readTimeout = (waitS + 20) * 1000
        if (token.isNotEmpty()) con.setRequestProperty("Authorization", "Bearer $token")
        if (body != null) {
            con.doOutput = true
            con.setRequestProperty("Content-Type", "application/json")
            con.outputStream.use { it.write(body.toString().toByteArray()) }
        }
        val code = con.responseCode
        line?.replied()
        if (code != 200) {
            val msg = try {
                JSONObject(con.errorStream.bufferedReader().readText()).optString("error")
            } catch (_: Exception) { "" }.ifEmpty { "erreur $code" }
            if (code == 401 || code == 403) throw Refused(msg)
            throw java.io.IOException(msg)
        }
        return JSONObject(con.inputStream.bufferedReader().readText())
    }

    /** Un morceau déchiffré d'un fichier envoyé par le PC (voir `PhoneFiles`). */
    fun filePart(a: Account, id: String, n: Int): ByteArray {
        val con = URL("https://${a.host}/v1/files/$id/$n").openConnection() as HttpURLConnection
        con.connectTimeout = 15_000
        con.readTimeout = 60_000
        con.setRequestProperty("Authorization", "Bearer ${a.token}")
        val code = con.responseCode
        if (code == 404) throw PhoneFiles.Lost("il n'est plus sur le serveur")
        if (code != 200) throw java.io.IOException("erreur $code")
        val raw = con.inputStream.use { it.readBytes() }
        return openRaw(a, PhoneFiles.aad(a.space, id, n), raw) ?: throw PhoneFiles.Lost("contenu illisible")
    }

    /** Dépose un morceau chiffré d'un fichier pour le PC (voir `ShareToPc`). */
    fun sendPart(a: Account, id: String, n: Int, plain: ByteArray) {
        val raw = sealRaw(a, PhoneFiles.aad(a.space, id, n), plain)
        val con = URL("https://${a.host}/v1/files/$id/$n").openConnection() as HttpURLConnection
        con.requestMethod = "POST"
        con.connectTimeout = 15_000
        con.readTimeout = 60_000
        con.doOutput = true
        con.setFixedLengthStreamingMode(raw.size)
        con.setRequestProperty("Authorization", "Bearer ${a.token}")
        con.setRequestProperty("Content-Type", "application/octet-stream")
        con.outputStream.use { it.write(raw) }
        val code = con.responseCode
        if (code == 401 || code == 403) throw ShareToPc.Refused("ce téléphone n'a plus accès au compte")
        if (code != 200) throw java.io.IOException("erreur $code")
        con.inputStream.use { it.readBytes() }
    }

    /** Requête brute, pour les envois en direct (`Passage`) : code et contenu de la réponse. */
    fun raw(a: Account, method: String, path: String, body: ByteArray?): Pair<Int, ByteArray> {
        val con = URL("https://${a.host}$path").openConnection() as HttpURLConnection
        con.requestMethod = method
        con.connectTimeout = 15_000
        con.readTimeout = 60_000
        con.setRequestProperty("Authorization", "Bearer ${a.token}")
        if (body != null) {
            con.doOutput = true
            con.setFixedLengthStreamingMode(body.size)
            con.setRequestProperty("Content-Type", "application/octet-stream")
            con.outputStream.use { it.write(body) }
        }
        val code = con.responseCode
        return code to ((if (code < 400) con.inputStream else con.errorStream)?.use { it.readBytes() } ?: ByteArray(0))
    }

    /** Efface un fichier du relais. */
    fun dropFile(a: Account, id: String) { call(a, "DELETE", "/v1/files/$id", null) }

    private val filer = Executors.newSingleThreadExecutor()
    /** Fichiers en attente : pris à part, pour ne pas retarder la synchro. */
    private fun filesSoon(c: Context) {
        if (load(c, PhoneLinks.LIST).length() > 0) aside(c) { PhoneLinks.show(c) }
        if (load(c, "phoneFiles").length() > 0) aside(c) { PhoneFiles.fetch(c) }
        directNow(c)
    }

    /** Annonces d'envoi direct : jamais derrière un téléchargement de la file. Chaque réception a son propre fil. */
    private fun directNow(c: Context) {
        if (load(c, Direct.LIST).length() > 0) runCatching { Direct.check(c) }.onFailure { Log.w(TAG, "envoi direct", it) }
    }

    /** À part, en gardant le téléphone éveillé jusqu'au bout (dix minutes au plus). */
    private fun aside(c: Context, f: () -> Unit) {
        val wake = c.getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "aeria:fichiers")
        wake.acquire(600_000)
        filer.execute { try { f() } finally { if (wake.isHeld) wake.release() } }
    }

    /** État pour l'écran : vrai = à jour, faux = hors ligne, null = pas jumelé ou accès refusé. */
    @Volatile var online: Boolean? = null
        private set

    private val sending = Any()
    /** Un envoi au plus (texte clair), et un élément au plus : le serveur refuse au-delà de 8 Mio une fois chiffré. */
    private const val MAX_SEND = 1 shl 20
    private const val MAX_ITEM = 5 shl 20

    /** Prochain envoi. Un élément trop gros reste ici : il bloquerait tout ce qui le suit. */
    internal fun batch(all: List<JSONObject>): List<JSONObject> {
        val out = mutableListOf<JSONObject>()
        var size = 0
        for (ch in all) {
            val n = ch.toString().toByteArray().size
            if (n > MAX_ITEM) { Log.w(TAG, "élément trop gros, gardé ici : ${ch.optString("k")}"); continue }
            if (out.isNotEmpty() && (size + n > MAX_SEND || out.size == 200)) break
            size += n
            out += ch
        }
        return out
    }

    /** Envoie ce qui attend, puis reçoit les changements (attente de `waitS` s au plus s'il n'y en a pas). */
    private fun exchange(c: Context, waitS: Int, line: Line? = null): Boolean {
        line?.failed = false
        val a = account(c) ?: return false
        // Compte changé pendant l'attente : la réponse concerne l'ancien.
        fun stale() = account(c)?.token != a.token
        try {
            // Un seul fil envoie à la fois : sinon les mêmes changements partiraient en double.
            synchronized(sending) { while (true) {
                val batch = batch(synchronized(this) { ledger(c).outbox.toList() })
                if (batch.isEmpty()) break
                val plain = JSONObject().put("dev", "tel").put("changes", JSONArray(batch)).toString().toByteArray()
                call(a, "POST", "/v1/changes", JSONObject().put("blob", seal(a, plain)))
                synchronized(this) {
                    val l = ledger(c)
                    l.outbox.removeAll { o -> batch.any { it.toString() == o.toString() } }
                    write(c, "sync", l.json())
                }
            } }
            var more = true
            var changed = false
            var wait = waitS
            while (more) {
                val seen = synchronized(this) { ledger(c).seen }
                val r = call(a, "GET", "/v1/changes?since=$seen&wait=$wait", null, wait, line)
                if (stale()) return false
                // Changements reçus : on prend la suite sans attendre, puis l'écran est prévenu aussitôt
                // (sinon une nouvelle requête longue le retarderait jusqu'à 25 s).
                wait = 0
                val items = r.getJSONArray("items")
                more = items.length() > 0 && r.getLong("last") != seen
                changed = absorb(c, a, items, r.getLong("last")) || changed
                // Le PC attend : on ouvre le passage sans finir ce tour de synchro.
                directNow(c)
                if (items.length() == 0) break
            }
            online = true
            return changed
        } catch (_: Refused) {
            if (stale()) return false
            online = null
            forget(c)
            prefs(c).edit().putBoolean("refused", true).apply()
            return true
        } catch (e: Exception) {
            Log.i(TAG, "synchro : ${e.message}")
            online = false
            line?.failed = true
            return false
        }
    }

    @Synchronized
    private fun absorb(c: Context, a: Account, items: JSONArray, last: Long): Boolean {
        val l = ledger(c)
        val lists = mutableMapOf<String, JSONArray>()
        var settings: JSONObject? = null
        for (i in 0 until items.length()) {
            val plain = open(a, items.getJSONObject(i).getString("blob")) ?: continue
            val changes = JSONObject(String(plain)).optJSONArray("changes") ?: continue
            for (j in 0 until changes.length()) {
                val ch = changes.getJSONObject(j)
                val kind = ch.optString("k")
                if (kind !in LISTS && kind != "settings") continue
                if (!l.accept(ch)) continue
                val id = ch.getString("id")
                val d = ch.opt("d").takeIf { it != JSONObject.NULL }
                if (kind == "settings") {
                    val s = settings ?: loadObject(c, "settings").also { settings = it }
                    if (d is JSONObject && d.has("v")) s.put(id, d.get("v")) else s.remove(id)
                    continue
                }
                val list = lists.getOrPut(kind) { load(c, kind) }
                val at = (0 until list.length()).firstOrNull { list.optJSONObject(it)?.optString("id") == id }
                when {
                    d is JSONObject && at != null -> list.put(at, d)
                    d is JSONObject -> list.put(d)
                    d == null && at != null -> list.remove(at)
                }
            }
        }
        l.seen = last
        for ((k, v) in lists) write(c, k, v)
        if ("reminders" in lists) Reminders.schedule(c)
        settings?.let { write(c, "settings", it) }
        write(c, "sync", l.json())
        return lists.isNotEmpty() || settings != null
    }

    private fun notifyChange() = main.post { listeners.toList().forEach { it() } }

    /** Synchro complète, en attendant la réponse (tâche de fond). Vrai si des données ont changé. */
    fun syncBlocking(c: Context): Boolean {
        val app = c.applicationContext
        if (account(app) == null) return false
        val changed = exchange(app, 0)
        if (changed) notifyChange()
        // Ici on attend la fin : la tâche de fond s'arrête juste après.
        PhoneLinks.show(app)
        PhoneFiles.fetch(app)
        return changed
    }

    /** Synchro rapide (envoi + réception sans attente). */
    fun syncSoon(c: Context) {
        val app = c.applicationContext
        if (account(app) == null) return
        worker.execute { exchange(app, 0); notifyChange(); filesSoon(app) }
    }

    /** Tant que l'écran est visible : requêtes longues, les changements du PC arrivent aussitôt. */
    fun startLive(c: Context) {
        val app = c.applicationContext
        val me = ++live
        Thread {
            var pause = 2_000L
            while (live == me && account(app) != null) {
                val before = online
                // Le premier échange n'attend rien : on sait tout de suite si on est relié.
                val changed = exchange(app, if (online == null) 0 else 25)
                if (changed || before != online) notifyChange()
                filesSoon(app)
                if (online == false) { Thread.sleep(pause); pause = minOf(pause * 2, 60_000) } else pause = 2_000
            }
        }.start()
    }

    fun stopLive() { live++ }

    /** Un tour de la réception instantanée (`LinkService`) : attend jusqu'à `waitS` s un changement du PC. */
    fun listen(c: Context, waitS: Int, line: Line) {
        val app = c.applicationContext
        val before = online
        if (exchange(app, waitS, line) || before != online) notifyChange()
        filesSoon(app)
    }
}

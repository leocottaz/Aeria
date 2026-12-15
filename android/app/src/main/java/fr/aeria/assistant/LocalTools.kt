package fr.aeria.assistant

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.provider.ContactsContract
import java.text.Normalizer
import java.util.Locale
import kotlin.math.abs
import kotlin.math.pow
import kotlin.math.sqrt

/** Outils exacts du modèle local : calcul, conversions, contacts. */
object LocalTools {
    fun norm(s: String) = Normalizer.normalize(s.lowercase(), Normalizer.Form.NFD).replace(Regex("\\p{M}"), "")

    // ------------------------------------------------------------ calcul

    /** Évalue « 12,5 * (3 + 4)² », « 20 % de 80 »… ; null si illisible. */
    fun calc(expr: String): Double? = try {
        val e = norm(expr).replace(',', '.').replace('×', '*').replace('÷', '/').replace('x', '*')
            .replace("²", "^2").replace("³", "^3").replace(Regex("\\s+"), "")
            .replace(Regex("([0-9.]+)%de"), "($1/100)*").replace("%of", "/100*")
            .replace(Regex("racine(carree)?(de)?"), "sqrt").replace("=", "")
        Parser(e).run { val v = expr(); if (i != s.length) null else v.takeIf { it.isFinite() } }
    } catch (_: Exception) { null }

    private class Parser(val s: String) {
        var i = 0
        private fun peek() = s.getOrNull(i)
        fun expr(): Double {
            var v = term()
            while (true) v = when (peek()) { '+' -> { i++; v + term() }; '-' -> { i++; v - term() }; else -> return v }
        }
        private fun term(): Double {
            var v = power()
            while (true) v = when (peek()) {
                '*' -> { i++; v * power() }
                '/' -> { i++; v / power() }
                '%' -> { i++; v / 100 }
                else -> return v
            }
        }
        private fun power(): Double {
            val b = unary()
            return if (peek() == '^') { i++; b.pow(power()) } else b
        }
        private fun unary(): Double = when (peek()) {
            '-' -> { i++; -unary() }
            '+' -> { i++; unary() }
            else -> atom()
        }
        private fun atom(): Double {
            if (s.startsWith("sqrt", i)) { i += 4; return sqrt(atom()) }
            if (s.startsWith("pi", i)) { i += 2; return Math.PI }
            if (peek() == '(') { i++; val v = expr(); require(peek() == ')'); i++; return v }
            val start = i
            while (peek()?.let { it.isDigit() || it == '.' } == true) i++
            require(i > start)
            return s.substring(start, i).toDouble()
        }
    }

    /** 1234.5 → « 1 234,5 » ; au plus 10 chiffres significatifs. */
    fun show(v: Double): String {
        if (abs(v) >= 1e15 || (v != 0.0 && abs(v) < 1e-6)) return String.format(Locale.FRANCE, "%.6e", v)
        val r = java.math.BigDecimal(v).round(java.math.MathContext(10)).stripTrailingZeros()
        val f = java.text.DecimalFormat("#,##0.##########", java.text.DecimalFormatSymbols(Locale.FRANCE))
        return f.format(r).replace(' ', ' ').replace(' ', ' ')
    }

    // ------------------------------------------------------------ conversions

    private class U(val dim: String, val f: Double)
    private val UNITS: Map<String, U> = buildMap {
        fun add(dim: String, f: Double, vararg names: String) = names.forEach { put(it, U(dim, f)) }
        add("l", 1.0, "m", "metre", "metres", "meter", "meters")
        add("l", 1e3, "km", "kilometre", "kilometres", "kilometer")
        add("l", 0.01, "cm", "centimetre", "centimetres")
        add("l", 0.001, "mm", "millimetre", "millimetres")
        add("l", 0.0254, "in", "pouce", "pouces", "inch", "inches")
        add("l", 0.3048, "ft", "pied", "pieds", "foot", "feet")
        add("l", 0.9144, "yd", "yard", "yards")
        add("l", 1609.344, "mi", "mile", "miles")
        add("l", 1852.0, "nm", "milles nautiques", "mille nautique")
        add("m", 1.0, "kg", "kilo", "kilos", "kilogramme", "kilogrammes")
        add("m", 0.001, "g", "gramme", "grammes")
        add("m", 1e-6, "mg", "milligramme", "milligrammes")
        add("m", 1000.0, "t", "tonne", "tonnes")
        add("m", 0.45359237, "lb", "lbs", "livre", "livres", "pound", "pounds")
        add("m", 0.028349523125, "oz", "once", "onces", "ounce", "ounces")
        add("m", 6.35029318, "st", "stone", "stones")
        add("v", 1.0, "l", "litre", "litres", "liter")
        add("v", 0.001, "ml", "millilitre", "millilitres")
        add("v", 0.01, "cl", "centilitre", "centilitres")
        add("v", 0.1, "dl", "decilitre", "decilitres")
        add("v", 1000.0, "m3", "metre cube", "metres cubes")
        add("v", 3.785411784, "gal", "gallon", "gallons")
        add("v", 0.473176473, "pint", "pinte us")
        add("v", 0.56826125, "pinte", "pintes", "pint uk")
        add("v", 0.2365882365, "cup", "cups", "tasse", "tasses")
        add("v", 0.0295735295625, "fl oz", "floz")
        add("v", 0.015, "cuillere a soupe", "cas", "tbsp")
        add("v", 0.005, "cuillere a cafe", "cac", "tsp")
        add("s", 1.0, "m/s")
        add("s", 1 / 3.6, "km/h", "kmh")
        add("s", 0.44704, "mph")
        add("s", 0.514444, "noeud", "noeuds", "kt", "knot", "knots")
        add("a", 1.0, "m2", "metre carre", "metres carres")
        add("a", 1e4, "ha", "hectare", "hectares")
        add("a", 1e6, "km2")
        add("a", 4046.8564224, "acre", "acres")
        add("a", 0.09290304, "ft2", "pied carre", "pieds carres")
        add("t", 1.0, "s", "sec", "seconde", "secondes")
        add("t", 60.0, "min", "minute", "minutes")
        add("t", 3600.0, "h", "heure", "heures")
        add("t", 86400.0, "j", "jour", "jours", "day", "days")
        add("t", 604800.0, "semaine", "semaines")
        add("d", 1.0, "o", "octet", "octets", "b", "byte", "bytes")
        add("d", 1e3, "ko", "kb"); add("d", 1e6, "mo", "mb"); add("d", 1e9, "go", "gb"); add("d", 1e12, "to", "tb")
        add("d", 1024.0, "kio", "kib"); add("d", 1024.0.pow(2), "mio", "mib"); add("d", 1024.0.pow(3), "gio", "gib")
        add("e", 1.0, "joule", "joules")
        add("e", 4184.0, "kcal", "calorie", "calories")
        add("e", 3.6e6, "kwh")
        add("p", 1.0, "w", "watt", "watts"); add("p", 1000.0, "kw"); add("p", 735.49875, "ch", "cheval", "chevaux"); add("p", 745.69987, "hp")
    }
    private val TEMP = mapOf("c" to "c", "°c" to "c", "celsius" to "c", "degre" to "c", "degres" to "c",
        "f" to "f", "°f" to "f", "fahrenheit" to "f", "k" to "k", "kelvin" to "k")

    private fun unit(s: String) = norm(s).trim().removeSuffix(".").let { it.removePrefix("en ").removePrefix("de ") }

    /** « 5 | miles | km » → « 5 miles = 8,04672 km » ; null si les unités ne vont pas ensemble. */
    fun convert(value: String, from: String, to: String): String? {
        val v = calc(value) ?: return null
        val a = unit(from); val b = unit(to)
        val ta = TEMP[a]; val tb = TEMP[b]
        val out = if (ta != null && tb != null) {
            val c = when (ta) { "f" -> (v - 32) * 5 / 9; "k" -> v - 273.15; else -> v }
            when (tb) { "f" -> c * 9 / 5 + 32; "k" -> c + 273.15; else -> c }
        } else {
            // « l » (litre) et « j » (jour, joule) : on prend l'unité de même nature que l'autre.
            val ua = UNITS[a]; val ub = UNITS[b]
            if (ua == null || ub == null || ua.dim != ub.dim) return null
            v * ua.f / ub.f
        }
        return "${show(v)} ${from.trim()} = ${show(out)} ${to.trim()}"
    }

    // ------------------------------------------------------------ contacts

    fun contactsAllowed(c: Context) = c.checkSelfPermission(Manifest.permission.READ_CONTACTS) == PackageManager.PERMISSION_GRANTED

    /** Un numéro tel quel, ou le contact dont le nom ressemble le plus. (nom, numéro) ; null si rien. */
    fun phone(c: Context, who: String): Pair<String, String>? {
        val digits = who.filter { it.isDigit() || it == '+' }
        if (digits.count { it.isDigit() } >= 6 && who.none { it.isLetter() }) return who.trim() to digits
        if (!contactsAllowed(c)) return null
        val want = norm(who).filter { it.isLetterOrDigit() || it == ' ' }.trim()
        if (want.isEmpty()) return null
        val all = mutableListOf<Pair<String, String>>()
        c.contentResolver.query(ContactsContract.CommonDataKinds.Phone.CONTENT_URI,
            arrayOf(ContactsContract.CommonDataKinds.Phone.DISPLAY_NAME, ContactsContract.CommonDataKinds.Phone.NUMBER, ContactsContract.CommonDataKinds.Phone.IS_PRIMARY),
            null, null, ContactsContract.CommonDataKinds.Phone.IS_PRIMARY + " DESC")?.use { cur ->
            while (cur.moveToNext()) all += (cur.getString(0) ?: continue) to (cur.getString(1) ?: continue)
        }
        return bestContact(want, all)
    }

    /** Nom exact, puis tous les mots présents, puis le prénom. */
    fun bestContact(want: String, all: List<Pair<String, String>>): Pair<String, String>? {
        val n = all.map { it to norm(it.first).filter { ch -> ch.isLetterOrDigit() || ch == ' ' }.trim() }
        val words = want.split(' ').filter { it.isNotEmpty() }
        return (n.firstOrNull { it.second == want }
            ?: n.firstOrNull { x -> words.all { w -> x.second.split(' ').any { it.startsWith(w) } } }
            ?: n.firstOrNull { it.second.split(' ').firstOrNull() == words.firstOrNull() })?.first
    }
}

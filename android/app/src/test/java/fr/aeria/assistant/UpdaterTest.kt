package fr.aeria.assistant

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class UpdaterTest {
    @Test
    fun numerosDeVersion() {
        assertEquals(1050099, Updater.code("v1.5.0"))
        assertEquals(1050002, Updater.code("v1.5.0-dev2"))
        assertEquals(1050000, Updater.code("1.5.0-dev"))
        // Préversions avant la stable, la stable avant la suivante.
        assertTrue(Updater.code("v1.5.0-dev10")!! > Updater.code("v1.5.0-dev9")!!)
        assertTrue(Updater.code("v1.5.0")!! > Updater.code("v1.5.0-dev10")!!)
        assertTrue(Updater.code("v1.5.1-dev1")!! > Updater.code("v1.5.0")!!)
        assertTrue(Updater.code("v2.0.0")!! > Updater.code("v1.99.99")!!)
        assertNull(Updater.code("v1.5"))
        assertNull(Updater.code("v1.5.0/../x"))
        assertNull(Updater.code("v100.0.0"))
    }

    @Test
    fun empreinte() {
        val h = "a".repeat(64)
        val sums = "${"b".repeat(64)}  Aeria-v1.5.0-windows-x64-setup.exe\n$h  Aeria-v1.5.0-android.apk\n"
        assertEquals(h, Updater.expectedHash(sums, "Aeria-v1.5.0-android.apk"))
        assertNull(Updater.expectedHash(sums, "Aeria-v1.5.1-android.apk"))
        assertNull(Updater.expectedHash("abc  Aeria-v1.5.0-android.apk", "Aeria-v1.5.0-android.apk"))
    }
}

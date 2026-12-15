import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

// Version : `-PaeriaVersion=1.5.0` (ou 1.5.0-dev2) en release, sinon build local « 0.0.0-local ».
// Même calcul que Updater.code() : 1.5.0-dev2 → 1050002, 1.5.0 → 1050099 (la stable passe après ses préversions).
val aeriaVersion = (findProperty("aeriaVersion") as String?)?.removePrefix("v") ?: "0.0.0-local"
fun versionCodeOf(v: String): Int {
    val (base, pre) = v.split("-", limit = 2).let { it[0] to it.getOrElse(1) { "" } }
    val n = base.split(".").map { it.toInt() }
    require(n.size == 3 && n.all { it in 0..99 }) { "Version invalide : $v" }
    val p = if (pre.isEmpty()) 99 else (Regex("\\d+$").find(pre)?.value?.toInt() ?: 0).coerceIn(0, 98)
    return (((n[0] * 100 + n[1]) * 100 + n[2]) * 100 + p).coerceAtLeast(1)
}

// Clé de signature des releases : fichier .properties (storeFile, storePassword, keyAlias, keyPassword) hors du dépôt,
// `AERIA_SIGNING` ou `%USERPROFILE%\Android\aeria-release.properties`. Toutes les versions doivent être signées avec
// la MÊME clé, sinon Android refuse la mise à jour. Sans ce fichier : clé de debug (APK qu'on ne peut pas mettre à jour).
val signing = (System.getenv("AERIA_SIGNING") ?: "${System.getProperty("user.home")}/Android/aeria-release.properties")
    .let { file(it) }.takeIf { it.isFile }
    ?.let { f -> Properties().apply { f.inputStream().use { load(it) } } }

android {
    namespace = "fr.aeria.assistant"
    compileSdk = 35

    defaultConfig {
        applicationId = "fr.aeria.assistant"
        minSdk = 30 // WindowInsets.Type (Android 11)
        targetSdk = 35
        versionCode = versionCodeOf(aeriaVersion)
        versionName = aeriaVersion
        resValue("string", "app_name", "Aeria")
        // Le modèle local (LiteRT-LM) n'existe qu'en 64 bits ARM.
        ndk { abiFilters += "arm64-v8a" }
    }

    signingConfigs {
        if (signing != null) create("aeria") {
            storeFile = file(signing.getProperty("storeFile"))
            storePassword = signing.getProperty("storePassword")
            keyAlias = signing.getProperty("keyAlias")
            keyPassword = signing.getProperty("keyPassword")
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("aeria") ?: signingConfigs.getByName("debug")
        }
        // Debug (installé par câble) = une appli à part, « Aeria dev » (fr.aeria.assistant.dev) : elle cohabite avec
        // l'appli publiée, a ses propres données et ne se met pas à jour depuis GitHub (voir Updater.disabled).
        debug {
            applicationIdSuffix = ".dev"
            resValue("string", "app_name", "Aeria dev")
        }
    }

    // Le lint d'AGP 8.7 plante sur du code Kotlin 2.4 (IncompatibleClassChangeError).
    lint { checkReleaseBuilds = false }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

dependencies {
    // Modèle de langue sur le téléphone (Gemma 4, LFM2.5), GPU via OpenCL.
    implementation("com.google.ai.edge.litertlm:litertlm-android:0.20.1")
    testImplementation("junit:junit:4.13.2")
}

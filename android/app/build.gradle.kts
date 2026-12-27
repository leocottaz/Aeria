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

    // Règles communes en Rust, compilées par `rustPhone`.
    sourceSets.getByName("main").jniLibs.srcDir(layout.buildDirectory.dir("rust/apk"))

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

// Règles communes (`core/`, par `android/bridge/`) : une bibliothèque pour le téléphone, une autre pour les tests, qui
// tournent sur cette machine. Il faut Rust, sa cible aarch64-linux-android et le NDK. Cargo voit seul ce qui a changé.
val windows = System.getProperty("os.name").startsWith("Windows")
val rustOut = layout.buildDirectory.dir("rust").get().asFile
val cargo = file("${System.getProperty("user.home")}/.cargo/bin/cargo${if (windows) ".exe" else ""}").let { if (it.isFile) it.path else "cargo" }

fun Exec.bridge(vararg more: String) {
    workingDir = rootDir.parentFile
    commandLine(listOf(cargo, "build", "--locked", "--profile", "android", "-p", "aeria-bridge", "--target-dir", rustOut.path) + more)
}

val rustPhone by tasks.registering(Exec::class) {
    val target = "aarch64-linux-android"
    bridge("--target", target)
    val sdk = android.sdkDirectory
    doFirst {
        val ndk = File(sdk, "ndk").listFiles().orEmpty().maxByOrNull { it.name.substringBefore('.').toIntOrNull() ?: 0 }
            ?: throw GradleException("NDK absent : sdkmanager \"ndk;29.0.14206865\"")
        val host = File(ndk, "toolchains/llvm/prebuilt").listFiles().orEmpty().first { it.isDirectory }
        environment("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", File(host, "bin/${target}30-clang${if (windows) ".cmd" else ""}").path)
        // Pages de 16 Ko : exigées par les téléphones récents.
        environment("CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS", "-Clink-arg=-Wl,-z,max-page-size=16384")
    }
    doLast {
        File(rustOut, "$target/android/libaeria_bridge.so").copyTo(File(rustOut, "apk/arm64-v8a/libaeria_bridge.so"), overwrite = true)
    }
}
tasks.named("preBuild") { dependsOn(rustPhone) }

val rustHost by tasks.registering(Exec::class) { bridge() }
tasks.withType<Test>().configureEach {
    dependsOn(rustHost)
    systemProperty("java.library.path", File(rustOut, "android").path)
}

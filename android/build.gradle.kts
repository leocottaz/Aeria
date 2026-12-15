// LiteRT-LM 0.20 est compilé pour Java 25 : il faut un D8/R8 plus récent que celui d'AGP 8.7.
buildscript {
    repositories { google() }
    dependencies { classpath("com.android.tools:r8:9.6.2") }
}

plugins {
    id("com.android.application") version "8.7.3" apply false
    id("org.jetbrains.kotlin.android") version "2.4.21" apply false
}

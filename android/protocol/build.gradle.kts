plugins { alias(libs.plugins.kotlin.jvm) }

kotlin {
    compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) }
}
java {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
}

dependencies {
    api(libs.json)
    testImplementation(kotlin("test"))
    testImplementation("org.junit.jupiter:junit-jupiter-api:5.13.4")
    testImplementation("org.bouncycastle:bcpkix-jdk18on:1.81")
}

tasks.test {
    useJUnitPlatform()
    // Set by scripts/test.sh; the interop test is skipped without it.
    System.getenv("TETHERLINK_INTEROP")?.let { environment("TETHERLINK_INTEROP", it); inputs.file(it) }
    System.getenv("TETHERLINK_VPEER")?.let { environment("TETHERLINK_VPEER", it); inputs.file(it) }
    System.getenv("TETHERLINK_SIGNAL")?.let { environment("TETHERLINK_SIGNAL", it); inputs.file(it) }
    inputs.dir(rootProject.file("../testvectors"))
    testLogging { events("passed", "skipped", "failed"); exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL }
}

import com.android.build.api.artifact.SingleArtifact
import com.android.build.api.variant.BuiltArtifactsLoader
import groovy.json.JsonSlurper
import java.net.URI
import java.util.Base64
import java.util.zip.ZipFile
import javax.xml.XMLConstants
import javax.xml.parsers.DocumentBuilderFactory

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jlleitschuh.gradle.ktlint")
    id("ee.momokaya.native-producers")
}

val workspace = rootProject.layout.projectDirectory.dir("../..")
val nativeAbis = listOf("arm64-v8a", "x86_64")
val buildProfile =
    providers.gradleProperty("dogsled.buildProfile").orElse("dev").map { profile ->
        require(profile in setOf("dev", "e2e")) { "Unknown dogsled build profile: $profile" }
        profile
    }

layout.buildDirectory.set(
    buildProfile.map { profile -> layout.projectDirectory.dir(if (profile == "dev") "build" else "build/e2e") },
)

fun setting(
    property: String,
    environment: String,
): Provider<String> = providers.gradleProperty("dogsled.$property").orElse(providers.environmentVariable(environment))

fun quoted(value: String): String = "\"" + value.replace("\\", "\\\\").replace("\"", "\\\"") + "\""

android {
    namespace = "ee.dogsled.android"
    compileSdk = 37
    ndkVersion = "30.0.16248370"
    defaultConfig {
        applicationId = "ee.dogsled.android"
        minSdk = 26
        targetSdk = 37
        ndk { abiFilters += nativeAbis }
        versionCode = 1
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        buildConfigField("String", "API_URL", quoted(setting("apiUrl", "ANDROID_API_URL").get()))
        buildConfigField("String", "SUPABASE_URL", quoted(setting("supabaseUrl", "ANDROID_SUPABASE_URL").get()))
        buildConfigField("String", "SUPABASE_PUBLISHABLE_KEY", quoted(setting("supabaseKey", "SUPABASE_PUBLISHABLE_KEY").get()))
    }
    buildFeatures {
        buildConfig = true
        compose = true
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

momokayaNative {
    workspaceDirectory.set(workspace)
    generators.register("core") {
        moonTarget.set("core:generate-kotlin")
        sourceDirectory.set(rootProject.layout.projectDirectory.dir("generated/core/codegen"))
        kotlinIncludes.set(listOf("**/*.kt"))
        // This producer emits Kotlin only. Do not package arbitrary JSON as resources.
        fixtureIncludes.set(emptyList())
    }
    generators.register("brand") {
        moonTarget.set("brand:tokens")
        sourceDirectory.set(workspace.dir("brand/generated/android"))
        resourceSubdirectory.set("res")
    }
    packs.register("debug") {
        moonTarget.set("core:pack-android-debug")
        sourceDirectory.set(rootProject.layout.projectDirectory.dir("generated/core/debug"))
        kotlinSubdirectory.set("kotlin")
        androidJniSubdirectory.set("jniLibs")
        hostJniSubdirectory.set("desktopJniLibs")
    }
    packs.register("release") {
        moonTarget.set("core:pack-android-release")
        sourceDirectory.set(rootProject.layout.projectDirectory.dir("generated/core/release"))
        kotlinSubdirectory.set("kotlin")
        androidJniSubdirectory.set("jniLibs")
        hostJniSubdirectory.set("desktopJniLibs")
    }
}

abstract class VerifyReleaseConfiguration : DefaultTask() {
    @get:Input abstract val apiUrl: Property<String>

    @get:Input abstract val supabaseUrl: Property<String>

    @get:Input abstract val publishableKey: Property<String>

    @TaskAction
    fun verify() {
        listOf(apiUrl.get(), supabaseUrl.get()).forEach { value ->
            val uri = runCatching { URI(value) }.getOrNull()
            check(uri != null && uri.scheme == "https" && !uri.host.isNullOrBlank() && uri.userInfo == null) {
                "Release endpoints require HTTPS URLs without credentials."
            }
            val host = uri.host.lowercase()
            check(
                host !in setOf("localhost", "0.0.0.0", "10.0.2.2", "::1", "[::1]") &&
                    !host.startsWith("127.") &&
                    !host.endsWith(".localhost"),
            ) {
                "Release endpoints must not use development hosts."
            }
        }
        val key = publishableKey.get()
        val legacyAnon =
            runCatching {
                val parts = key.split('.')
                check(parts.size == 3)
                val payload = String(Base64.getUrlDecoder().decode(parts[1]), Charsets.UTF_8)
                (JsonSlurper().parseText(payload) as? Map<*, *>)?.get("role") == "anon"
            }.getOrDefault(false)
        check((key.startsWith("sb_publishable_") && key.length > "sb_publishable_".length) || legacyAnon) {
            "Set a public Supabase publishable or legacy anon key for release."
        }
    }
}

val verifyReleaseConfiguration =
    tasks.register<VerifyReleaseConfiguration>("verifyReleaseConfiguration") {
        apiUrl.set(setting("apiUrl", "ANDROID_API_URL"))
        supabaseUrl.set(setting("supabaseUrl", "ANDROID_SUPABASE_URL"))
        publishableKey.set(setting("supabaseKey", "SUPABASE_PUBLISHABLE_KEY"))
    }

abstract class VerifyReleaseArtifact : DefaultTask() {
    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val apkDirectory: DirectoryProperty

    @get:InputFile
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val mergedManifest: RegularFileProperty

    @get:Input abstract val expectedAbis: ListProperty<String>

    @get:Input abstract val requiredLibraries: ListProperty<String>

    @get:Input abstract val signingConfiguration: Property<String>

    @get:Internal abstract val builtArtifacts: Property<BuiltArtifactsLoader>

    @TaskAction
    fun verify() {
        check(signingConfiguration.get() != "debug") { "Release must not use debug signing." }
        logger.lifecycle("Release signing configuration: ${signingConfiguration.get()}")
        val factory = DocumentBuilderFactory.newInstance()
        factory.isNamespaceAware = true
        factory.setFeature(XMLConstants.FEATURE_SECURE_PROCESSING, true)
        factory.setAttribute(XMLConstants.ACCESS_EXTERNAL_DTD, "")
        factory.setAttribute(XMLConstants.ACCESS_EXTERNAL_SCHEMA, "")
        val document = factory.newDocumentBuilder().parse(mergedManifest.get().asFile)
        val application = document.getElementsByTagName("application").item(0) as org.w3c.dom.Element
        val namespace = "http://schemas.android.com/apk/res/android"
        check(application.getAttributeNS(namespace, "debuggable") != "true") { "Release must not be debuggable." }
        check(application.getAttributeNS(namespace, "usesCleartextTraffic") != "true") { "Release must not allow cleartext traffic." }
        val artifacts = checkNotNull(builtArtifacts.get().load(apkDirectory.get())) { "Release APK metadata is missing." }
        check(artifacts.elements.isNotEmpty()) { "Release APKs are missing." }
        val libraries = mutableSetOf<String>()
        artifacts.elements.forEach { artifact ->
            ZipFile(artifact.outputFile).use { apk ->
                apk.entries().asSequence().forEach { entry ->
                    check(!entry.name.startsWith("fixtures/") && !entry.name.contains("desktopJniLibs/")) {
                        "Host JNI or test fixtures entered the release APK."
                    }
                    check(!entry.name.endsWith("/network_security_config.xml")) {
                        "Debug network policy entered the release APK."
                    }
                    if (entry.name.startsWith("lib/") && entry.name.endsWith(".so")) {
                        libraries.add(entry.name)
                    }
                }
            }
        }
        val abis = libraries.map { it.split('/')[1] }.toSet()
        check(abis == expectedAbis.get().toSet()) { "Release APK ABI coverage differs from the declared native pack." }
        requiredLibraries.get().forEach { library ->
            expectedAbis.get().forEach { abi ->
                check("lib/$abi/$library" in libraries) { "Release APK is missing required producer library $library for ABI $abi." }
            }
        }
    }
}

tasks.matching { it.name == "preReleaseBuild" }.configureEach {
    dependsOn(verifyReleaseConfiguration)
}

ktlint {
    filter { exclude { it.file.path.contains("/build/generated/") } }
}

val deployer =
    configurations.create("deployer") {
        isCanBeConsumed = false
        attributes { attribute(Usage.USAGE_ATTRIBUTE, objects.named(Usage.JAVA_RUNTIME)) }
    }

abstract class DeployArguments : CommandLineArgumentProvider {
    @get:Internal abstract val adb: Property<String>

    @get:Internal abstract val deviceSerial: Property<String>

    @get:Internal abstract val cacheDirectory: DirectoryProperty

    @get:Internal abstract val applicationId: Property<String>

    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val apkDirectory: DirectoryProperty

    @get:Internal abstract val builtArtifacts: Property<BuiltArtifactsLoader>

    override fun asArguments(): Iterable<String> {
        val apk = checkNotNull(builtArtifacts.get().load(apkDirectory.get())) { "No APK in ${apkDirectory.get()}." }
        return listOf(
            adb.get(),
            deviceSerial.get(),
            cacheDirectory.get().asFile.path,
            applicationId.get(),
            ".MainActivity",
            apk.elements.single().outputFile,
        )
    }
}
androidComponents {
    beforeVariants(selector().all()) { builder ->
        checkNotNull(builder.hostTests["UnitTest"]).enable = true
    }
    onVariants { variant ->
        if (variant.buildType == "release") {
            tasks.register<VerifyReleaseArtifact>("verifyReleaseArtifact") {
                dependsOn(verifyReleaseConfiguration)
                apkDirectory.set(variant.artifacts.get(SingleArtifact.APK))
                mergedManifest.set(variant.artifacts.get(SingleArtifact.MERGED_MANIFEST))
                builtArtifacts.set(variant.artifacts.getBuiltArtifactsLoader())
                expectedAbis.set(nativeAbis)
                requiredLibraries.set(listOf("libdogsled_core.so"))
                signingConfiguration.set(
                    android.buildTypes
                        .getByName("release")
                        .signingConfig
                        ?.name ?: "unsigned",
                )
            }
        }
        if (variant.buildType == "debug") {
            val arguments =
                objects.newInstance<DeployArguments>().apply {
                    adb.set(androidComponents.sdkComponents.sdkDirectory.map { it.file("platform-tools/adb").asFile.path })
                    deviceSerial.set(providers.environmentVariable("ANDROID_SERIAL"))
                    cacheDirectory.set(layout.buildDirectory.dir("deployer"))
                    applicationId.set(variant.applicationId)
                    apkDirectory.set(variant.artifacts.get(SingleArtifact.APK))
                    builtArtifacts.set(variant.artifacts.getBuiltArtifactsLoader())
                }
            tasks.register<JavaExec>("devDebug") {
                classpath = deployer
                mainClass = "ee.momokaya.android.deployer.MainKt"
                argumentProviders.add(arguments)
            }
        }
    }
}

dependencies {
    deployer("ee.momokaya:android-deployer:9.4.1")
    implementation("androidx.camera:camera-camera2:1.7.0")
    implementation("androidx.camera:camera-lifecycle:1.7.0")
    implementation("androidx.camera:camera-view:1.7.0")
    implementation("com.google.mlkit:barcode-scanning:17.3.0")
    implementation("com.squareup.okhttp3:okhttp:5.5.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.11.0")
    implementation(platform("androidx.compose:compose-bom:2026.09.00"))
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.11.0")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material3:material3-adaptive-navigation-suite")
    androidTestImplementation(platform("androidx.compose:compose-bom:2026.09.00"))
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
    androidTestImplementation("junit:junit:4.13.2")
    testImplementation("junit:junit:4.13.2")
    debugImplementation(platform("androidx.compose:compose-bom:2026.09.00"))
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}

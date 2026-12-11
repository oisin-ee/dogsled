import com.android.build.api.artifact.SingleArtifact
import com.android.build.api.variant.Aapt2
import com.android.build.api.variant.BuiltArtifactsLoader
import java.io.ByteArrayOutputStream
import java.util.zip.ZipFile
import javax.inject.Inject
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

val configuredApiUrl = setting("apiUrl", "ANDROID_API_URL")
val approvedReleaseOrigin = setting("approvedOrigin", "DOGSLED_APPROVED_ORIGIN")

// The distribution job (scripts/distribute.sh) supplies the release version and the upload key.
// Without the key, the release stays unsigned.
val releaseVersionName =
    providers.environmentVariable("DOGSLED_VERSION_NAME").orElse("0.1.0").map { name ->
        require(Regex("""[0-9]+\.[0-9]+\.[0-9]+""").matches(name)) { "DOGSLED_VERSION_NAME must be <major>.<minor>.<patch>." }
        name
    }
val releaseVersionCode =
    providers.environmentVariable("DOGSLED_VERSION_CODE").orElse("1").map { code ->
        requireNotNull(code.toIntOrNull()?.takeIf { it in 1..2_100_000_000 }) { "DOGSLED_VERSION_CODE must be a positive integer." }
    }
val uploadKeystore = providers.environmentVariable("DOGSLED_ANDROID_KEYSTORE")

fun uploadSecret(environment: String): String =
    requireNotNull(providers.environmentVariable(environment).orNull?.takeIf { it.isNotEmpty() }) {
        "DOGSLED_ANDROID_KEYSTORE needs $environment."
    }

android {
    namespace = "ee.dogsled.android"
    compileSdk = 37
    ndkVersion = "30.0.16248370"
    defaultConfig {
        applicationId = "ee.dogsled.android"
        minSdk = 26
        targetSdk = 37
        ndk { abiFilters += nativeAbis }
        versionCode = releaseVersionCode.get()
        versionName = releaseVersionName.get()
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        buildConfigField("String", "API_URL", quoted(configuredApiUrl.get()))
    }
    signingConfigs {
        if (uploadKeystore.isPresent) {
            create("upload") {
                storeFile = file(uploadKeystore.get())
                storePassword = uploadSecret("DOGSLED_ANDROID_KEYSTORE_PASSWORD")
                keyAlias = uploadSecret("DOGSLED_ANDROID_KEY_ALIAS")
                keyPassword = uploadSecret("DOGSLED_ANDROID_KEY_PASSWORD")
            }
        }
    }
    buildTypes {
        getByName("release") { signingConfig = signingConfigs.findByName("upload") }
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
        // `brand:tokens` writes the Nunito font and the brand marks beside the XML.
        resourceIncludes.set(listOf("**/*.xml", "font/*.ttf", "drawable-nodpi/*.webp"))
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

object DirectEntrance {
    private val format = Regex("""http://([0-9]{1,3}(?:\.[0-9]{1,3}){3}):([0-9]{1,5})""")

    fun host(
        origin: String,
        requireTailnet: Boolean,
    ): String {
        val match = requireNotNull(format.matchEntire(origin)) { "Use http://<IPv4>:<port> for the direct entrance." }
        val (host, port) = match.destructured
        val octets = host.split('.')
        require(octets.all { it.toInt() in 0..255 && it.toInt().toString() == it }) { "Invalid direct entrance IPv4 address." }
        require(port.toInt() in 1..65535 && port.toInt().toString() == port) { "Invalid direct entrance port." }
        require(!requireTailnet || (octets[0] == "100" && octets[1].toInt() in 64..127)) { "Release requires a tailnet IPv4 address." }
        return host
    }
}

abstract class GenerateDirectEntrance : DefaultTask() {
    @get:Input abstract val apiUrl: Property<String>

    @get:OutputDirectory abstract val resources: DirectoryProperty

    @TaskAction
    fun generate() {
        val host = DirectEntrance.host(apiUrl.get(), requireTailnet = false)
        val policy = resources.file("xml/direct_entrance.xml").get().asFile
        policy.parentFile.mkdirs()
        policy.writeText(
            """
            <network-security-config>
                <base-config cleartextTrafficPermitted="false" />
                <domain-config cleartextTrafficPermitted="true">
                    <domain includeSubdomains="false">$host</domain>
                </domain-config>
            </network-security-config>
            """.trimIndent(),
        )
    }
}

abstract class VerifyReleaseConfiguration : DefaultTask() {
    @get:Input abstract val apiUrl: Property<String>

    @get:Input abstract val approvedOrigin: Property<String>

    @TaskAction
    fun verify() {
        val origin = apiUrl.get()
        DirectEntrance.host(origin, requireTailnet = true)
        check(origin == approvedOrigin.get()) { "The release endpoint differs from the approved origin." }
    }
}

abstract class VerifyReleaseArtifact : DefaultTask() {
    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val apkDirectory: DirectoryProperty

    @get:InputFile
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val mergedManifest: RegularFileProperty

    @get:Nested abstract val aapt2: Property<Aapt2>

    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val apkAnalyzer: RegularFileProperty

    @get:Input abstract val appNamespace: Property<String>

    @get:Inject abstract val execOperations: ExecOperations

    @get:Input abstract val approvedOrigin: Property<String>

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
        check(application.getAttributeNS(namespace, "networkSecurityConfig") == "@xml/direct_entrance") {
            "Release must reference the direct entrance policy."
        }
        val approvedHost = DirectEntrance.host(approvedOrigin.get(), requireTailnet = true)
        val artifacts = checkNotNull(builtArtifacts.get().load(apkDirectory.get())) { "Release APK metadata is missing." }
        check(artifacts.elements.isNotEmpty()) { "Release APKs are missing." }
        val libraries = mutableSetOf<String>()
        artifacts.elements.forEach { artifact ->
            verifyPolicy(artifact.outputFile, approvedHost)
            verifyBuildConfig(artifact.outputFile)
            ZipFile(artifact.outputFile).use { apk ->
                apk.entries().asSequence().forEach { entry ->
                    check(!entry.name.startsWith("fixtures/") && !entry.name.contains("desktopJniLibs/")) {
                        "Host JNI or test fixtures entered the release APK."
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

    // Both tools can print the private origin. Keep their output in memory, not in the build log.
    private fun inspect(
        tool: File,
        vararg arguments: String,
    ): String {
        val output = ByteArrayOutputStream()
        execOperations.exec {
            executable(tool)
            args(*arguments)
            standardOutput = output
            errorOutput = ByteArrayOutputStream()
        }
        return output.toString(Charsets.UTF_8.name())
    }

    private fun verifyBuildConfig(apk: String) {
        val fields =
            inspect(apkAnalyzer.get().asFile, "dex", "code", "--class", "${appNamespace.get()}.BuildConfig", apk)
                .lineSequence()
                .filter { it.startsWith(".field ") }
                .map { it.substringBefore(" = ").substringAfterLast(' ').substringBefore(':') to it.substringAfter(" = ", "") }
                .toList()
        // AGP supplies the standard fields. API_URL is the only permitted project setting.
        val allowed = setOf("APPLICATION_ID", "BUILD_TYPE", "DEBUG", "VERSION_CODE", "VERSION_NAME", "API_URL")
        val apiUrl = fields.singleOrNull { it.first == "API_URL" }?.second
        check(fields.all { it.first in allowed } && apiUrl == "\"${approvedOrigin.get()}\"") {
            "The packaged BuildConfig must contain only the approved API URL and standard Android fields."
        }
    }

    private fun verifyPolicy(
        apk: String,
        host: String,
    ) {
        // Resolve the compiled resource, rejecting aliases and configuration-specific replacements.
        val tool =
            aapt2
                .get()
                .executable
                .get()
                .asFile
        val table = inspect(tool, "dump", "resources", apk).lines()
        val resource = Regex("""    resource 0x[0-9a-f]+ xml/direct_entrance(?: .*)?""")
        val index = table.indices.singleOrNull { resource.matches(table[it]) }
        checkNotNull(index) { "Expected one direct entrance resource in the release APK." }
        val values = table.drop(index + 1).takeWhile { it.startsWith("      ") }
        val file = Regex("""      \(\) \(file\) (\S+) type=XML""").matchEntire(values.singleOrNull().orEmpty())
        checkNotNull(file) { "The direct entrance policy must be a single, unqualified XML file." }

        // Compare the entire compiled tree, including nesting, attributes and domain text.
        val elementLine = Regex("""(?m)^( *E: [\w-]+) \(line=[0-9]+\)$""")
        val tree = inspect(tool, "dump", "xmltree", "--file", file.groupValues[1], apk).trimEnd().replace(elementLine, "$1")
        check(
            tree ==
                """
                E: network-security-config
                    E: base-config
                      A: cleartextTrafficPermitted=false
                    E: domain-config
                      A: cleartextTrafficPermitted=true
                        E: domain
                          A: includeSubdomains=false
                            T: '$host'
                """.trimIndent(),
        ) { "The compiled release policy does not allow exactly the approved host." }
    }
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
        val policy =
            tasks.register<GenerateDirectEntrance>("generate${variant.name.replaceFirstChar { it.uppercase() }}DirectEntrance") {
                apiUrl.set(configuredApiUrl)
            }
        checkNotNull(variant.sources.res).addGeneratedSourceDirectory(policy, GenerateDirectEntrance::resources)
        if (variant.buildType == "release") {
            val verifyReleaseConfiguration =
                tasks.register<VerifyReleaseConfiguration>("verifyReleaseConfiguration") {
                    apiUrl.set(configuredApiUrl)
                    approvedOrigin.set(approvedReleaseOrigin)
                }
            tasks.matching { it.name == "preReleaseBuild" }.configureEach { dependsOn(verifyReleaseConfiguration) }
            tasks.register<VerifyReleaseArtifact>("verifyReleaseArtifact") {
                dependsOn(verifyReleaseConfiguration)
                apkDirectory.set(variant.artifacts.get(SingleArtifact.APK))
                mergedManifest.set(variant.artifacts.get(SingleArtifact.MERGED_MANIFEST))
                aapt2.set(androidComponents.sdkComponents.aapt2)
                apkAnalyzer.set(androidComponents.sdkComponents.sdkDirectory.map { it.file("cmdline-tools/latest/bin/apkanalyzer") })
                appNamespace.set(variant.namespace)
                approvedOrigin.set(approvedReleaseOrigin)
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
    implementation("com.mikepenz:multiplatform-markdown-renderer-m3:0.45.0")
    androidTestImplementation(platform("androidx.compose:compose-bom:2026.09.00"))
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
    androidTestImplementation("junit:junit:4.13.2")
    testImplementation("junit:junit:4.13.2")
    debugImplementation(platform("androidx.compose:compose-bom:2026.09.00"))
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}

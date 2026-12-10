package ee.momokaya.gradle

import org.gradle.testkit.runner.BuildResult
import org.gradle.testkit.runner.GradleRunner
import org.gradle.testkit.runner.TaskOutcome
import org.gradle.tooling.BuildAction
import org.gradle.tooling.BuildController
import org.gradle.tooling.GradleConnector
import org.gradle.tooling.events.OperationType
import org.gradle.tooling.events.ProgressListener
import org.gradle.tooling.events.task.TaskStartEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.ObjectInputStream
import java.io.ObjectOutputStream
import java.io.Serializable
import java.util.zip.ZipFile
import java.util.zip.ZipInputStream

class NativeProducersTest {
    @get:Rule
    val temporary = TemporaryFolder()

    private lateinit var root: File

    private val testKitDirectory: File
        get() = File(System.getProperty("org.gradle.testkit.dir"))

    private val nestedGradleArguments: List<String>
        get() = if (System.getProperty("nestedGradleOffline").toBooleanStrict()) listOf("--offline") else emptyList()

    @Before
    fun fixture() {
        root = temporary.newFolder("workspace with spaces")
        write(
            "settings.gradle",
            """
            pluginManagement { repositories { google(); mavenCentral(); gradlePluginPortal() } }
            dependencyResolutionManagement { repositories { google(); mavenCentral() } }
            rootProject.name = 'fixture'
        """,
        )
        write(
            "gradle.properties",
            """
            org.gradle.jvmargs=-Xmx768m
            org.gradle.workers.max=2
        """,
        )
        write(
            "build.gradle",
            """
            plugins {
                id 'com.android.library'
                id 'ee.momokaya.native-producers'
            }
            android {
                namespace = 'sample'
                compileSdk = 37
                defaultConfig { minSdk = 26 }
                testFixtures { enable = true }
                packaging { jniLibs { keepDebugSymbols += ['**/*.so'] } }
            }
            androidComponents {
                beforeVariants(selector().all()) { builder ->
                    builder.hostTests['UnitTest'].enable = true
                }
            }
            dependencies { testImplementation 'junit:junit:4.13.2' }
            momokayaNative {
                workspaceDirectory.set(layout.projectDirectory)
                generators {
                    core {
                        moonTarget.set('core:generate-kotlin')
                        sourceDirectory.set(layout.projectDirectory.dir('produced/core'))
                        kotlinIncludes.set(['**/*.kt'])
                        fixtureIncludes.set(['fixtures/**/*.json'])
                    }
                    board {
                        moonTarget.set('board:generate-kotlin')
                        sourceDirectory.set(layout.projectDirectory.dir('produced/board'))
                        kotlinIncludes.set(['**/*.kt'])
                        fixtureIncludes.set(['fixtures/**/*.json'])
                        fixtureDestination.set(ee.momokaya.gradle.FixtureDestination.TEST_FIXTURES)
                    }
                    brand {
                        moonTarget.set('brand:tokens')
                        sourceDirectory.set(layout.projectDirectory.dir('produced/brand'))
                        resourceSubdirectory.set('res')
                        resourceIncludes.set(['**/*.xml', 'raw/*.txt'])
                    }
                }
                packs {
                    debug {
                        moonTarget.set('core:pack-android-debug')
                        sourceDirectory.set(layout.projectDirectory.dir('produced/debug'))
                        kotlinSubdirectory.set('kotlin')
                        androidJniSubdirectory.set('jniLibs')
                        hostJniSubdirectory.set('desktopJniLibs')
                    }
                    release {
                        moonTarget.set('core:pack-android-release')
                        sourceDirectory.set(layout.projectDirectory.dir('produced/release'))
                        kotlinSubdirectory.set('kotlin')
                        androidJniSubdirectory.set('jniLibs')
                        hostJniSubdirectory.set('desktopJniLibs')
                    }
                }
            }
        """,
        )
        write("src/main/AndroidManifest.xml", "<manifest />")
        write(
            "src/test/java/sample/GeneratedTest.java",
            """
            package sample;
            import org.junit.Test;
            import static org.junit.Assert.*;
            public class GeneratedTest {
                @Test public void generatedSourcesAndRuntimeResources() throws Exception {
                    assertEquals("generated", Generated.VALUE);
                    assertEquals("board", Board.VALUE);
                    assertNotNull(Bridge.BUILD_TYPE);
                    ClassLoader loader = getClass().getClassLoader();
                    assertNotNull(loader.getResource("fixtures/core.json"));
                    for (String resource : new String[] {
                        "linux-x86_64/libsample.so",
                        "darwin-arm64/libsample.dylib",
                        "darwin-x86_64/libsample.dylib"
                    }) {
                        try (java.io.InputStream input = loader.getResourceAsStream(resource)) {
                            assertNotNull(resource, input);
                            assertEquals("host-" + Bridge.BUILD_TYPE,
                                new String(input.readAllBytes(), java.nio.charset.StandardCharsets.UTF_8));
                        }
                        assertNull(loader.getResource("desktopJniLibs/" + resource));
                    }
                    assertNull(loader.getResource("arm64-v8a/libsample.so"));
                }
            }
        """,
        )
    }

    @Test
    fun `assembly and host tests reuse configuration cache and route outputs`() {
        val arguments = arrayOf("assembleDebug", "assembleDebugTestFixtures", "testDebugUnitTest")
        val first = run(*arguments)
        assertTrue(first.output, first.output.contains("Configuration cache entry stored"))
        assertEquals(TaskOutcome.SUCCESS, first.task(":testDebugUnitTest")?.outcome)
        val second = run(*arguments)
        assertTrue(second.output, second.output.contains("Reusing configuration cache"))
        assertEquals(TaskOutcome.UP_TO_DATE, second.task(":momokayaGenerateCoreKotlin")?.outcome)
        assertEquals(TaskOutcome.SUCCESS, second.task(":momokayaGenerateCore")?.outcome)
        assertEquals(TaskOutcome.SUCCESS, second.task(":momokayaPackDebug")?.outcome)
        assertEquals(2, calls().count { it == "core:pack-android-debug" })
        assertFalse(calls().contains("core:pack-android-release"))
        val main = aarEntries("fixture-debug.aar")
        assertTrue(main.contains("jni/arm64-v8a/libsample.so"))
        assertFalse(main.any { it.contains("linux-x86_64") || it.contains("darwin-") || it.endsWith(".json") })
        val classes = aarClassEntries("fixture-debug.aar")
        assertTrue(classes.contains("sample/Generated.class"))
        assertFalse(classes.any { it.endsWith(".json") || it.endsWith(".so") })
        val fixtureAar = File(root, "build/outputs/aar").listFiles()!!.single { it.name != "fixture-debug.aar" }
        assertTrue(aarClassEntries(fixtureAar.name).contains("fixtures/board.json"))
        assertTrue(File(root, "build/generated/momokaya/generators/brand/res/values/brand.xml").isFile)
        assertTrue(File(root, "build/generated/momokaya/generators/brand/res/raw/brand_sample.txt").isFile)
        assertFalse(File(root, "build/generated/momokaya/generators/brand/res/raw/excluded.bin").exists())
    }

    @Test
    fun `sync staging removes stale generated files after consulting Moon`() {
        run("assembleDebug", "testDebugUnitTest")
        val staged = File(root, "build/generated/momokaya/generators/core/kotlin/Stale.kt")
        assertTrue(staged.isFile)
        write("remove-stale", "")
        val result = run("assembleDebug", "testDebugUnitTest")
        assertTrue(result.output, result.output.contains("Reusing configuration cache"))
        assertFalse(staged.exists())
        assertEquals(2, calls().count { it == "core:generate-kotlin" })
    }

    @Test
    fun `missing generator output fails rather than compiling stale staging`() {
        run("assembleDebug")
        File(root, "produced/core").deleteRecursively()
        write("omit-core", "")
        val failed = run("assembleDebug", failure = true)
        assertTrue(failed.output, failed.output.contains("Missing expected producer output directory"))
        assertNotNull(failed.task(":momokayaGenerateCoreKotlin"))
    }

    @Test
    fun `empty expected output selection fails explicitly`() {
        write("omit-core", "")
        write("produced/core/not-kotlin.json", "{}")
        val failed = run("assembleDebug", failure = true)
        assertTrue(failed.output, failed.output.contains("Missing expected producer outputs"))
    }

    @Test
    fun `debug release debug requests select disjoint packs`() {
        val first = run("assembleDebug", "testDebugUnitTest")
        assertHostJni(first, "debug")
        val release = run("assembleRelease", "testReleaseUnitTest")
        assertHostJni(release, "release")
        assertNotNull(release.task(":momokayaPackRelease"))
        assertEquals(null, release.task(":momokayaPackDebug"))
        assertTrue(File(root, "build/generated/momokaya/packs/release/kotlin/Bridge.kt").readText().contains("release"))
        val debug = run("assembleDebug", "testDebugUnitTest")
        assertHostJni(debug, "debug", TaskOutcome.UP_TO_DATE)
        assertTrue(debug.output, debug.output.contains("Reusing configuration cache"))
        assertEquals(null, debug.task(":momokayaPackRelease"))
        assertTrue(File(root, "build/generated/momokaya/packs/debug/kotlin/Bridge.kt").readText().contains("debug"))
        assertEquals(
            listOf("core:pack-android-debug", "core:pack-android-release", "core:pack-android-debug"),
            calls().filter {
                it.startsWith("core:pack-android-")
            },
        )
    }

    @Test
    fun `missing pack output fails`() {
        write("omit-debug", "")
        val failed = run("assembleDebug", failure = true)
        assertTrue(failed.output, failed.output.contains("Missing expected producer output directory"))
    }

    @Test
    fun `missing fixture output fails in test resources staging`() {
        write("omit-core-fixtures", "")
        val failed = run("testDebugUnitTest", failure = true)
        assertTrue(failed.output, failed.output.contains("Missing expected producer outputs"))
        assertEquals(TaskOutcome.FAILED, failed.task(":momokayaGenerateCoreFixtures")?.outcome)
    }

    @Test
    fun `missing test-fixture output fails in fixture resources staging`() {
        write("omit-board-fixtures", "")
        val failed = run("assembleDebugTestFixtures", failure = true)
        assertTrue(failed.output, failed.output.contains("Missing expected producer outputs"))
        assertEquals(TaskOutcome.FAILED, failed.task(":momokayaGenerateBoardFixtures")?.outcome)
    }

    @Test
    fun `application variants consume generated sources resources and JNI`() {
        val script = File(root, "build.gradle")
        script.writeText(
            script
                .readText()
                .replace("id 'com.android.library'", "id 'com.android.application'")
                .replace("testFixtures { enable = true }", "")
                .replace("defaultConfig { minSdk = 26 }", "defaultConfig { minSdk = 26; applicationId = 'ee.momokaya.fixture' }")
                .replace("FixtureDestination.TEST_FIXTURES", "FixtureDestination.HOST_TEST"),
        )
        val result = run("assembleDebug", "testDebugUnitTest")
        assertEquals(TaskOutcome.SUCCESS, result.task(":testDebugUnitTest")?.outcome)
        val apk = File(root, "build/outputs/apk/debug/fixture-debug.apk")
        ZipFile(apk).use { zip ->
            assertNotNull(zip.getEntry("lib/arm64-v8a/libsample.so"))
            assertEquals(null, zip.getEntry("fixtures/core.json"))
            assertEquals(null, zip.getEntry("linux-x86_64/libsample.so"))
        }
    }

    @Test
    fun `missing host JNI fails rather than silently losing runtime libraries`() {
        write("omit-host-jni", "")
        val failed = run("testDebugUnitTest", failure = true)
        assertTrue(failed.output, failed.output.contains("Missing expected producer output directory"))
        assertEquals(TaskOutcome.FAILED, failed.task(":momokayaPackDebugHostJni")?.outcome)
    }

    @Test
    fun `included build resolves the plugin without TestKit classpath injection`() {
        val source = File(System.getProperty("buildLogicDirectory"))
        val included = File(root, "build-logic")
        listOf("settings.gradle.kts", "build.gradle.kts", "src/main").forEach { path ->
            File(source, path).copyRecursively(File(included, path))
        }
        write(
            "settings.gradle",
            """
            pluginManagement {
                includeBuild('build-logic')
                repositories { google(); mavenCentral(); gradlePluginPortal() }
            }
            dependencyResolutionManagement { repositories { google(); mavenCentral() } }
            rootProject.name = 'fixture'
            """,
        )
        // Resolve both plugin IDs through standard consumer settings.
        val script = File(root, "build.gradle")
        script.writeText(script.readText().replace("id 'com.android.library'", "id 'com.android.library' version '9.4.1'"))
        val first = run("assembleDebug", "testDebugUnitTest", injectedClasspath = false)
        assertEquals(TaskOutcome.SUCCESS, first.task(":testDebugUnitTest")?.outcome)
        val second = run("assembleDebug", "testDebugUnitTest", injectedClasspath = false)
        assertTrue(second.output, second.output.contains("Reusing configuration cache"))
        assertEquals(2, calls().count { it == "core:pack-android-debug" })
    }

    @Test(timeout = 240_000)
    fun `tooling model exposes single module routes without executing tasks`() {
        modelFixture()
        val models = queryModels(listOf(":"))
        val model = models.getValue(":")!!
        assertModel(model, root)
        assertNoProducts(root)
        // Snapshot implementations must not retain mutable collection inputs or Gradle objects.
        val bytes = ByteArrayOutputStream()
        ObjectOutputStream(bytes).use { it.writeObject(model) }
        val restored = ObjectInputStream(ByteArrayInputStream(bytes.toByteArray())).use { it.readObject() as NativeProducerModel }
        assertEquals(model.projectPath, restored.projectPath)
    }

    @Test(timeout = 240_000)
    fun `tooling model reads overridden staging and producer properties`() {
        modelFixture()
        File(root, "build.gradle").appendText(
            """
            androidComponents {
                onVariants(selector().all()) { variant ->
                    tasks.named('momokayaGenerateCoreKotlin', ee.momokaya.gradle.StageNativeFiles) {
                        sourceDirectory.set(layout.projectDirectory.dir('different/source'))
                        includes.set(['changed/**/*.kt'])
                        destination.set(layout.buildDirectory.dir('different/destination'))
                    }
                    tasks.named('momokayaGenerateCore', ee.momokaya.gradle.ConsultMoon) {
                        workspaceDirectory.set(layout.projectDirectory.dir('different/workspace'))
                        arguments.set(['run', 'different:target'])
                    }
                }
            }
            """.trimIndent(),
        )
        val model = queryModels(listOf(":")).getValue(":")!!
        val generator = model.generators.single { it.name == "core" }
        assertEquals(File(root, "produced/core").absolutePath, generator.sourceDirectory)
        assertEquals(listOf("**/*.kt"), generator.kotlinIncludes)
        model.variants.forEach { variant ->
            val route = variant.routes.single { it.registration == "core" && it.kind == "kotlin" }
            assertEquals(File(root, "different/source").absolutePath, route.sourceDirectory)
            assertEquals(listOf("changed/**/*.kt"), route.includes)
            assertEquals(File(root, "build/different/destination").absolutePath, route.destination)
            assertEquals(File(root, "different/workspace").absolutePath, route.producerWorkspaceDirectory)
            assertEquals(listOf("run", "different:target"), route.producerArguments)
        }
        assertNoProducts(root)
    }

    @Test(timeout = 240_000)
    fun `tooling inventory distinguishes modules with and without adapter`() {
        modelFixture()
        val script = File(root, "build.gradle").readText()
        write(
            "app/build.gradle",
            script
                .replace("id 'com.android.library'", "id 'com.android.application'")
                .replace("testFixtures { enable = true }", "")
                .replace("FixtureDestination.TEST_FIXTURES", "FixtureDestination.HOST_TEST"),
        )
        write("library/build.gradle", script)
        write("app/src/main/AndroidManifest.xml", "<manifest />")
        write("library/src/main/AndroidManifest.xml", "<manifest />")
        write("plain/build.gradle", "")
        write("build.gradle", defaultSentinel())
        File(root, "settings.gradle").appendText("\ninclude ':app', ':library', ':plain'\n")
        val models = queryModels(listOf(":", ":app", ":library", ":plain"))
        assertEquals(setOf(":", ":app", ":library", ":plain"), models.keys)
        assertEquals(null, models.getValue(":"))
        assertEquals(null, models.getValue(":plain"))
        assertModel(models.getValue(":app")!!, File(root, "app"), testFixtures = false)
        assertModel(models.getValue(":library")!!, File(root, "library"))
        listOf(root, File(root, "app"), File(root, "library")).forEach { assertNoProducts(it) }
    }

    @Test(timeout = 240_000)
    fun `tooling model omits disabled variants and host components`() {
        modelFixture()
        File(root, "build.gradle").appendText(
            """
            androidComponents {
                beforeVariants(selector().all()) { builder ->
                    if (builder.buildType == 'release') builder.enable = false
                    builder.hostTests['UnitTest'].enable = false
                }
            }
            """.trimIndent(),
        )
        val model = queryModels(listOf(":")).getValue(":")!!
        assertEquals(listOf("debug"), model.variants.map { it.name })
        val variant = model.variants.single()
        assertTrue(variant.hostTests.isEmpty())
        assertNotNull(variant.testFixtures)
        assertFalse(variant.routes.any { it.kind == "host-jni" || it.kind == "test-resources" })
        assertTrue(variant.routes.any { it.kind == "test-fixture-resources" })
        assertNoProducts(root)
    }

    @Test(timeout = 240_000)
    fun `tooling query rejects a missing required module`() {
        modelFixture()
        val failure = runCatching { queryModels(listOf(":missing")) }.exceptionOrNull()
        assertNotNull(failure)
        assertTrue(generateSequence(failure) { it.cause }.any { it.message.orEmpty().contains("Missing required module :missing") })
        assertNoProducts(root)
    }

    private fun modelFixture() {
        val source = File(System.getProperty("buildLogicDirectory"))
        val included = File(root, "build-logic")
        listOf("settings.gradle.kts", "build.gradle.kts", "src/main").forEach { path ->
            File(source, path).copyRecursively(File(included, path))
        }
        write(
            "settings.gradle",
            """
            pluginManagement {
                includeBuild('build-logic')
                repositories { google(); mavenCentral(); gradlePluginPortal() }
            }
            dependencyResolutionManagement { repositories { google(); mavenCentral() } }
            rootProject.name = 'fixture'
            """,
        )
        val script = File(root, "build.gradle")
        script.writeText(script.readText().replace("id 'com.android.library'", "id 'com.android.library' version '9.4.1'"))
        script.appendText("\n" + defaultSentinel())
    }

    private fun defaultSentinel() =
        """
        tasks.register('defaultSentinel') {
            doLast { throw new GradleException('Default task must never run during a model query') }
        }
        defaultTasks 'defaultSentinel'
        """.trimIndent() + "\n"

    private fun queryModels(required: List<String>): Map<String, NativeProducerModel?> {
        val connector =
            GradleConnector
                .newConnector()
                .forProjectDirectory(root)
                .useInstallation(File(System.getProperty("gradleInstallation")))
                .useGradleUserHomeDir(testKitDirectory)
        val tasks = mutableListOf<String>()
        connector.connect().use { connection ->
            // Do not schedule tasks. Even an empty task selection would execute defaults.
            val models =
                connection
                    .action(QueryModels(required))
                    .withArguments(nestedGradleArguments + listOf("--max-workers=2", "--stacktrace"))
                    .addProgressListener(
                        ProgressListener { event ->
                            if (event is TaskStartEvent) tasks.add(event.descriptor.taskPath)
                        },
                        OperationType.TASK,
                    ).run()
            assertTrue("Unexpected consumer tasks: $tasks", tasks.all { it.startsWith(":build-logic:") })
            return models
        }
    }

    private class QueryModels(
        private val required: List<String>,
    ) : BuildAction<Map<String, NativeProducerModel?>> {
        override fun execute(controller: BuildController): Map<String, NativeProducerModel?> {
            val projects = controller.buildModel.projects.associateBy { it.path }
            required.forEach { require(projects.containsKey(it)) { "Missing required module $it" } }
            return projects.mapValues { (_, project) ->
                check(controller.findModel(project, MissingModel::class.java) == null)
                controller.findModel(project, NativeProducerModel::class.java)
            }
        }
    }

    private interface MissingModel : Serializable

    private fun assertModel(
        model: NativeProducerModel,
        directory: File,
        testFixtures: Boolean = true,
    ) {
        val projectPath = if (directory == root) ":" else ":${directory.name}"
        val prefix = projectPath.trimEnd(':')
        assertEquals(1, model.version)
        assertEquals(projectPath, model.projectPath)
        assertEquals(directory.absolutePath, model.projectDirectory)
        assertEquals(directory.absolutePath, model.workspaceDirectory)
        assertEquals(setOf("core", "board", "brand"), model.generators.map { it.name }.toSet())
        assertEquals(setOf("debug", "release"), model.packs.map { it.name }.toSet())
        assertEquals(setOf("debug", "release"), model.variants.map { it.name }.toSet())
        assertEquals("res", model.generators.single { it.name == "brand" }.resourceSubdirectory)
        assertEquals(
            if (testFixtures) "TEST_FIXTURES" else "HOST_TEST",
            model.generators.single { it.name == "board" }.fixtureDestination,
        )
        model.variants.forEach { variant ->
            assertEquals(variant.buildType, variant.selectedPack)
            assertEquals(1, variant.hostTests.size)
            if (testFixtures) assertNotNull(variant.testFixtures) else assertEquals(null, variant.testFixtures)
            val pack = model.packs.single { it.name == variant.selectedPack }
            assertEquals("core:pack-android-${variant.buildType}", pack.moonTarget)
            assertEquals(File(directory, "produced/${pack.name}").absolutePath, pack.sourceDirectory)
            assertEquals("kotlin", pack.kotlinSubdirectory)
            assertEquals("jniLibs", pack.androidJniSubdirectory)
            assertEquals("desktopJniLibs", pack.hostJniSubdirectory)
            assertEquals(8, variant.routes.size)
            variant.routes.forEach { route ->
                assertTrue(route.stageTaskPath.startsWith("$prefix:momokaya"))
                assertEquals(directory.absolutePath, route.producerWorkspaceDirectory)
                assertEquals("run", route.producerArguments.first())
                assertTrue(route.destination.startsWith(File(directory, "build/generated/momokaya").absolutePath))
                assertTrue(route.includes.isNotEmpty())
                assertTrue(route.sourceDirectory.startsWith(File(directory, "produced").absolutePath))
                assertTrue(route.producerTaskPath.startsWith("$prefix:momokaya"))
            }
            val hostJni = variant.routes.single { it.kind == "host-jni" }
            assertEquals(variant.hostTests.single(), hostJni.component)
            assertEquals(pack.name, hostJni.registration)
            assertEquals(File(directory, "produced/${pack.name}/desktopJniLibs").absolutePath, hostJni.sourceDirectory)
            assertEquals(listOf("**/*.so", "**/*.dylib", "**/*.dll"), hostJni.includes)
            val fixtures = variant.routes.single { it.registration == "core" && it.kind == "test-resources" }
            assertEquals(variant.hostTests.single(), fixtures.component)
            assertEquals(File(directory, "produced/core").absolutePath, fixtures.sourceDirectory)
            assertEquals(listOf("fixtures/**/*.json"), fixtures.includes)
            val board = variant.routes.single { it.registration == "board" && it.kind.endsWith("resources") }
            assertEquals(if (testFixtures) variant.testFixtures else variant.hostTests.single(), board.component)
            assertEquals(if (testFixtures) "test-fixture-resources" else "test-resources", board.kind)
            assertEquals(variant.name, variant.routes.single { it.kind == "android-resources" }.component)
        }
    }

    private fun assertHostJni(
        result: BuildResult,
        mode: String,
        outcome: TaskOutcome = TaskOutcome.SUCCESS,
    ) {
        val suffix = mode.replaceFirstChar { it.uppercaseChar() }
        assertEquals(outcome, result.task(":momokayaPack${suffix}HostJni")?.outcome)
        val staged = File(root, "build/generated/momokaya/packs/$mode/hostJni")
        val paths = listOf("linux-x86_64/libsample.so", "darwin-arm64/libsample.dylib", "darwin-x86_64/libsample.dylib")
        assertEquals(
            paths.toSet(),
            staged
                .walkTopDown()
                .filter { it.isFile }
                .map { it.relativeTo(staged).invariantSeparatorsPath }
                .toSet(),
        )
        paths.forEach { assertEquals("host-$mode", File(staged, it).readText()) }
    }

    private fun assertNoProducts(directory: File) {
        assertFalse(File(directory, "produced").exists())
        assertFalse(File(directory, "moon-calls.txt").exists())
        assertFalse(File(directory, "build/generated").exists())
        assertFalse(File(directory, "build/outputs").exists())
    }

    private fun run(
        vararg tasks: String,
        failure: Boolean = false,
        injectedClasspath: Boolean = true,
    ): BuildResult {
        val runner =
            GradleRunner
                .create()
                .withProjectDir(root)
                .withTestKitDir(testKitDirectory)
                .withArguments(
                    tasks.toList() + nestedGradleArguments +
                        listOf("--configuration-cache", "--configuration-cache-problems=fail", "--stacktrace"),
                )
        if (injectedClasspath) runner.withPluginClasspath()
        return if (failure) runner.buildAndFail() else runner.build()
    }

    private fun calls() = File(root, "moon-calls.txt").readLines()

    private fun aarEntries(name: String): Set<String> =
        ZipFile(File(root, "build/outputs/aar/$name")).use { zip ->
            zip
                .entries()
                .asSequence()
                .map { it.name }
                .toSet()
        }

    private fun aarClassEntries(name: String): Set<String> =
        ZipFile(File(root, "build/outputs/aar/$name")).use { zip ->
            val bytes = zip.getInputStream(zip.getEntry("classes.jar")).readBytes()
            ZipInputStream(ByteArrayInputStream(bytes)).use { jar ->
                generateSequence { jar.nextEntry }.map { it.name }.toSet()
            }
        }

    private fun write(
        path: String,
        content: String,
    ) {
        File(root, path).apply {
            parentFile.mkdirs()
            writeText(content.trimIndent() + "\n")
        }
    }
}

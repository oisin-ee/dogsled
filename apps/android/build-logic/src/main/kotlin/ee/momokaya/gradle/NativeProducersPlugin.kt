package ee.momokaya.gradle

import com.android.build.api.variant.AndroidComponentsExtension
import com.android.build.api.variant.HasHostTests
import com.android.build.api.variant.HasTestFixtures
import com.android.build.api.variant.SourceDirectories
import org.gradle.api.GradleException
import org.gradle.api.Plugin
import org.gradle.api.Project
import org.gradle.api.file.Directory
import org.gradle.api.provider.Provider
import org.gradle.api.tasks.TaskProvider
import org.gradle.tooling.provider.model.ToolingModelBuilderRegistry
import javax.inject.Inject

class NativeProducersPlugin
    @Inject
    constructor(
        private val modelBuilders: ToolingModelBuilderRegistry,
    ) : Plugin<Project> {
        override fun apply(project: Project) {
            val extension = project.extensions.create("momokayaNative", NativeProducersExtension::class.java)
            val routing = NativeProducerRouting()
            project.extensions.add(NativeProducerRouting::class.java, "momokayaNativeRouting", routing)
            modelBuilders.register(NativeProducerModelBuilder())
            listOf("com.android.application", "com.android.library").forEach { plugin ->
                project.pluginManager.withPlugin(plugin) {
                    val components = project.extensions.getByType(AndroidComponentsExtension::class.java)
                    val generators = mutableMapOf<String, GeneratorTasks>()
                    val packs = mutableMapOf<String, PackTasks>()
                    components.onVariants(components.selector().all()) { variant ->
                        val binding =
                            NativeProducerRouting.VariantBinding(
                                variant.name,
                                variant.buildType,
                                (variant as? HasHostTests)
                                    ?.hostTests
                                    ?.values
                                    ?.map { it.name }
                                    .orEmpty(),
                                (variant as? HasTestFixtures)?.testFixtures?.name,
                            )
                        routing.variants.add(binding)
                        extension.generators.forEach { generator ->
                            val tasks = generators.getOrPut(generator.name) { registerGenerator(project, extension, generator) }

                            fun route(
                                sources: SourceDirectories?,
                                stage: TaskProvider<StageNativeFiles>,
                                kind: String,
                                component: String,
                            ) {
                                wire(sources, stage, kind, component)
                                binding.record("generator", generator.name, component, kind, stage, tasks.producer)
                            }
                            tasks.kotlin?.let { route(variant.sources.kotlin, it, "kotlin", variant.name) }
                            tasks.resources?.let { route(variant.sources.res, it, "android-resources", variant.name) }
                            tasks.fixtures?.let { fixtures ->
                                when (generator.fixtureDestination.get()) {
                                    FixtureDestination.HOST_TEST -> {
                                        val tests = (variant as? HasHostTests)?.hostTests.orEmpty()
                                        tests.values.forEach { route(it.sources.resources, fixtures, "test-resources", it.name) }
                                    }
                                    FixtureDestination.TEST_FIXTURES -> {
                                        val component =
                                            (variant as? HasTestFixtures)?.testFixtures
                                                ?: throw GradleException("Enable Android test fixtures for ${variant.name}")
                                        route(component.sources.resources, fixtures, "test-fixture-resources", component.name)
                                    }
                                }
                            }
                        }
                        if (!extension.packs.isEmpty()) {
                            val pack =
                                extension.packs.findByName(
                                    variant.buildType ?: throw GradleException("Native packs require an Android build type"),
                                )
                                    ?: throw GradleException("No native pack registered for build type ${variant.buildType}")
                            val tasks = packs.getOrPut(pack.name) { registerPack(project, extension, pack) }
                            binding.selectedPack = pack.name
                            wire(variant.sources.kotlin, tasks.kotlin, "Kotlin", variant.name)
                            binding.record("pack", pack.name, variant.name, "kotlin", tasks.kotlin, tasks.producer)
                            wire(variant.sources.jniLibs, tasks.androidJni, "Android JNI", variant.name)
                            binding.record("pack", pack.name, variant.name, "android-jni", tasks.androidJni, tasks.producer)
                            (variant as? HasHostTests)?.hostTests?.values?.forEach { test ->
                                test.configureTestTask { task ->
                                    task.classpath += project.files(tasks.hostJni.flatMap { it.destination })
                                }
                                binding.record("pack", pack.name, test.name, "host-jni", tasks.hostJni, tasks.producer)
                            }
                        }
                    }
                }
            }
        }

        private fun registerGenerator(
            project: Project,
            extension: NativeProducersExtension,
            generator: NativeGenerator,
        ): GeneratorTasks {
            val prefix = "momokayaGenerate${taskSuffix(generator.name)}"
            val producer = consult(project, extension, prefix, generator.moonTarget)
            val kotlin =
                generator.kotlinIncludes.get().takeIf { it.isNotEmpty() }?.let { includes ->
                    if (includes.any { !it.endsWith(".kt") }) {
                        throw GradleException("kotlinIncludes must select Kotlin files for ${generator.name}")
                    }
                    stage(project, prefix + "Kotlin", producer, generator.sourceDirectory, includes, "generators/${generator.name}/kotlin")
                }
            val fixtures =
                generator.fixtureIncludes.get().takeIf { it.isNotEmpty() }?.let { includes ->
                    stage(
                        project,
                        prefix + "Fixtures",
                        producer,
                        generator.sourceDirectory,
                        includes,
                        "generators/${generator.name}/fixtures",
                    )
                }
            val resources =
                generator.resourceSubdirectory.orNull?.let { subdirectory ->
                    val includes = generator.resourceIncludes.get()
                    if (includes.isEmpty()) {
                        throw GradleException("resourceIncludes must select resource files for ${generator.name}")
                    }
                    stage(
                        project,
                        prefix + "Resources",
                        producer,
                        generator.sourceDirectory.map { it.dir(relativePath(subdirectory)) },
                        includes,
                        "generators/${generator.name}/res",
                    )
                }
            if (kotlin == null && fixtures == null && resources == null) {
                throw GradleException("No expected outputs declared for generator ${generator.name}")
            }
            return GeneratorTasks(producer, kotlin, fixtures, resources)
        }

        private fun registerPack(
            project: Project,
            extension: NativeProducersExtension,
            pack: NativePack,
        ): PackTasks {
            val prefix = "momokayaPack${taskSuffix(pack.name)}"
            val producer = consult(project, extension, prefix, pack.moonTarget)

            fun directory(path: Provider<String>) =
                pack.sourceDirectory.zip(path) { root, subdirectory ->
                    root.dir(relativePath(subdirectory))
                }
            return PackTasks(
                producer,
                stage(
                    project,
                    prefix + "Kotlin",
                    producer,
                    directory(pack.kotlinSubdirectory),
                    listOf("**/*.kt"),
                    "packs/${pack.name}/kotlin",
                ),
                stage(
                    project,
                    prefix + "AndroidJni",
                    producer,
                    directory(pack.androidJniSubdirectory),
                    listOf("**/*.so"),
                    "packs/${pack.name}/androidJni",
                ),
                stage(
                    project,
                    prefix + "HostJni",
                    producer,
                    directory(pack.hostJniSubdirectory),
                    listOf("**/*.so", "**/*.dylib", "**/*.dll"),
                    "packs/${pack.name}/hostJni",
                ),
            )
        }

        private fun consult(
            project: Project,
            extension: NativeProducersExtension,
            name: String,
            target: Provider<String>,
        ) = project.tasks.register(name, ConsultMoon::class.java) {
            workspaceDirectory.set(extension.workspaceDirectory)
            arguments.set(target.map { listOf("run", it) })
        }

        private fun stage(
            project: Project,
            name: String,
            producer: TaskProvider<ConsultMoon>,
            source: Provider<Directory>,
            patterns: List<String>,
            output: String,
        ) = project.tasks.register(name, StageNativeFiles::class.java) {
            dependsOn(producer)
            sourceDirectory.set(source)
            includes.set(patterns)
            destination.set(project.layout.buildDirectory.dir("generated/momokaya/$output"))
        }

        private fun wire(
            sources: SourceDirectories?,
            task: TaskProvider<StageNativeFiles>,
            kind: String,
            variant: String,
        ) {
            if (sources == null) throw GradleException("$kind sources are unavailable for $variant")
            sources.addGeneratedSourceDirectory(task) { it.destination }
        }

        private fun taskSuffix(name: String): String {
            if (!name.matches(Regex("[A-Za-z][A-Za-z0-9]*"))) {
                throw GradleException("Native registration names must use letters and digits: $name")
            }
            return name.replaceFirstChar { it.uppercaseChar() }
        }

        private data class GeneratorTasks(
            val producer: TaskProvider<ConsultMoon>,
            val kotlin: TaskProvider<StageNativeFiles>?,
            val fixtures: TaskProvider<StageNativeFiles>?,
            val resources: TaskProvider<StageNativeFiles>?,
        )

        private data class PackTasks(
            val producer: TaskProvider<ConsultMoon>,
            val kotlin: TaskProvider<StageNativeFiles>,
            val androidJni: TaskProvider<StageNativeFiles>,
            val hostJni: TaskProvider<StageNativeFiles>,
        )
    }

private fun relativePath(path: String): String {
    if (path.isBlank() || path.startsWith("/") || path.contains('\\') || path.split('/').any { it == ".." }) {
        throw GradleException("Expected a relative producer subdirectory: $path")
    }
    return path
}

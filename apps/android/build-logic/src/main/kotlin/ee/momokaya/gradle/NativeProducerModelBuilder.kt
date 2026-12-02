package ee.momokaya.gradle

import org.gradle.api.Project
import org.gradle.api.tasks.TaskProvider
import org.gradle.tooling.provider.model.ToolingModelBuilder

internal class NativeProducerRouting {
    val variants = mutableListOf<VariantBinding>()

    class VariantBinding(
        val name: String,
        val buildType: String?,
        val hostTests: List<String>,
        val testFixtures: String?,
    ) {
        var selectedPack: String? = null
        val routes = mutableListOf<RouteBinding>()

        fun record(
            registrationKind: String,
            registration: String,
            component: String,
            kind: String,
            stage: TaskProvider<StageNativeFiles>,
            producer: TaskProvider<ConsultMoon>,
        ) {
            routes.add(RouteBinding(registrationKind, registration, component, kind, stage, producer))
        }
    }

    class RouteBinding(
        val registrationKind: String,
        val registration: String,
        val component: String,
        val kind: String,
        val stage: TaskProvider<StageNativeFiles>,
        val producer: TaskProvider<ConsultMoon>,
    )
}

class NativeProducerModelBuilder : ToolingModelBuilder {
    override fun canBuild(modelName: String): Boolean = modelName == NativeProducerModel::class.java.name

    override fun buildAll(
        modelName: String,
        project: Project,
    ): NativeProducerModel? {
        require(canBuild(modelName)) { "Unsupported native producer model: $modelName" }
        val extension = project.extensions.findByType(NativeProducersExtension::class.java) ?: return null
        val routing = project.extensions.getByType(NativeProducerRouting::class.java)
        return DefaultNativeProducerModel(
            project.path,
            project.projectDir.absolutePath,
            extension.workspaceDirectory
                .get()
                .asFile.absolutePath,
            extension.generators.map {
                DefaultNativeProducerModel.Generator(
                    it.name,
                    it.moonTarget.get(),
                    it.sourceDirectory
                        .get()
                        .asFile.absolutePath,
                    it.kotlinIncludes.get(),
                    it.fixtureIncludes.get(),
                    it.fixtureDestination.get().name,
                    it.resourceSubdirectory.orNull,
                )
            },
            extension.packs.map {
                DefaultNativeProducerModel.Pack(
                    it.name,
                    it.moonTarget.get(),
                    it.sourceDirectory
                        .get()
                        .asFile.absolutePath,
                    it.kotlinSubdirectory.get(),
                    it.androidJniSubdirectory.get(),
                    it.hostJniSubdirectory.get(),
                )
            },
            routing.variants.map { variant ->
                DefaultNativeProducerModel.Variant(
                    variant.name,
                    variant.buildType,
                    variant.selectedPack,
                    variant.hostTests,
                    variant.testFixtures,
                    variant.routes.map { route ->
                        // Realize only adapter tasks. Read final properties, including consumer overrides.
                        val stage = route.stage.get()
                        val producer = route.producer.get()
                        DefaultNativeProducerModel.Route(
                            route.registrationKind,
                            route.registration,
                            route.component,
                            route.kind,
                            stage.path,
                            stage.sourceDirectory
                                .get()
                                .asFile.absolutePath,
                            stage.includes.get(),
                            stage.destination
                                .get()
                                .asFile.absolutePath,
                            producer.path,
                            producer.workspaceDirectory
                                .get()
                                .asFile.absolutePath,
                            producer.arguments.get(),
                        )
                    },
                )
            },
        )
    }
}

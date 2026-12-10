package ee.momokaya.gradle

import org.gradle.api.Named
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.model.ObjectFactory
import org.gradle.api.provider.ListProperty
import org.gradle.api.provider.Property
import javax.inject.Inject

enum class FixtureDestination {
    HOST_TEST,
    TEST_FIXTURES,
}

abstract class NativeGenerator
    @Inject
    constructor(
        private val registrationName: String,
    ) : Named {
        override fun getName(): String = registrationName

        abstract val moonTarget: Property<String>
        abstract val sourceDirectory: DirectoryProperty
        abstract val kotlinIncludes: ListProperty<String>
        abstract val fixtureIncludes: ListProperty<String>
        abstract val fixtureDestination: Property<FixtureDestination>
        abstract val resourceSubdirectory: Property<String>

        /** Files under [resourceSubdirectory] that become Android resources. */
        abstract val resourceIncludes: ListProperty<String>

        init {
            kotlinIncludes.convention(emptyList())
            fixtureIncludes.convention(emptyList())
            resourceIncludes.convention(listOf("**/*.xml"))
            fixtureDestination.convention(FixtureDestination.HOST_TEST)
        }
    }

abstract class NativePack
    @Inject
    constructor(
        private val registrationName: String,
    ) : Named {
        override fun getName(): String = registrationName

        abstract val moonTarget: Property<String>
        abstract val sourceDirectory: DirectoryProperty
        abstract val kotlinSubdirectory: Property<String>
        abstract val androidJniSubdirectory: Property<String>
        abstract val hostJniSubdirectory: Property<String>
    }

abstract class NativeProducersExtension
    @Inject
    constructor(
        objects: ObjectFactory,
    ) {
        abstract val workspaceDirectory: DirectoryProperty

        val generators =
            objects.domainObjectContainer(NativeGenerator::class.java) { name ->
                objects.newInstance(NativeGenerator::class.java, name)
            }

        val packs =
            objects.domainObjectContainer(NativePack::class.java) { name ->
                objects.newInstance(NativePack::class.java, name)
            }
    }

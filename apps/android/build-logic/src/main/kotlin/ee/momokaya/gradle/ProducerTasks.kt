package ee.momokaya.gradle

import org.gradle.api.DefaultTask
import org.gradle.api.GradleException
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.file.FileSystemOperations
import org.gradle.api.provider.ListProperty
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.InputFiles
import org.gradle.api.tasks.Internal
import org.gradle.api.tasks.OutputDirectory
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction
import org.gradle.process.ExecOperations
import org.gradle.work.DisableCachingByDefault
import javax.inject.Inject

@DisableCachingByDefault(because = "Moon owns producer outputs and cache validation")
abstract class ConsultMoon
    @Inject
    constructor(
        private val processes: ExecOperations,
    ) : DefaultTask() {
        @get:Internal
        abstract val workspaceDirectory: DirectoryProperty

        @get:Input
        abstract val arguments: ListProperty<String>

        // Deliberately no outputs: Moon must check its own input closure on every request.
        @TaskAction
        fun consult() {
            processes
                .exec {
                    workingDir(workspaceDirectory.get())
                    commandLine(listOf("moon") + arguments.get())
                }.assertNormalExitValue()
        }
    }

@DisableCachingByDefault(because = "Local staging of Moon-owned outputs")
abstract class StageNativeFiles
    @Inject
    constructor(
        private val files: FileSystemOperations,
    ) : DefaultTask() {
        @get:InputFiles
        @get:PathSensitive(PathSensitivity.RELATIVE)
        abstract val sourceDirectory: DirectoryProperty

        @get:Input
        abstract val includes: ListProperty<String>

        @get:OutputDirectory
        abstract val destination: DirectoryProperty

        @TaskAction
        fun stage() {
            if (!sourceDirectory.get().asFile.isDirectory) {
                throw GradleException("Missing expected producer output directory: " + sourceDirectory.get())
            }
            val patterns = includes.get()
            val source = sourceDirectory.get().asFileTree.matching { include(patterns) }
            if (source.isEmpty) {
                throw GradleException("Missing expected producer outputs in " + sourceDirectory.get() + " matching " + includes.get())
            }
            files.sync {
                from(source)
                into(destination)
            }
        }
    }

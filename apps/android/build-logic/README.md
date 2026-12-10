# Native producer adapter

Copier owns this included build. Plugin `ee.momokaya.native-producers` adapts Moon outputs to Android sources and host-test classpaths. The adapter supports AGP 9.4.1 and the Gradle 9.8.0 wrapper. Its build requires JDK 21.

## Consumer contract

Include `build-logic` in `pluginManagement` in the Android settings file. Apply the plugin in an Android application or library module. The module owns SDK versions, ABI filters, signing, and build types.

```kotlin
import ee.momokaya.gradle.FixtureDestination

momokayaNative {
    workspaceDirectory.set(rootProject.layout.projectDirectory.dir("../.."))
    generators.register("core") {
        moonTarget.set("core:generate-kotlin")
        sourceDirectory.set(rootProject.layout.projectDirectory.dir("generated/core/codegen"))
        kotlinIncludes.set(listOf("**/*.kt"))
        fixtureIncludes.set(listOf("fixtures/**/*.json"))
        fixtureDestination.set(FixtureDestination.HOST_TEST)
    }
    generators.register("brand") {
        moonTarget.set("brand:tokens")
        sourceDirectory.set(workspaceDirectory.dir("brand/generated/android"))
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
```

Generator registrations can select Kotlin files, fixtures, Android resources, or a combination. Empty `kotlinIncludes` and `fixtureIncludes` disable those outputs. `resourceSubdirectory` has no default. `resourceIncludes` selects the files under it and defaults to `**/*.xml`; add patterns such as `font/*.ttf` or `drawable-nodpi/*.webp` to stage fonts or images. Each registration must declare at least one output selection.

`FixtureDestination.HOST_TEST` is the default. Fixtures enter enabled host tests through generated resource providers. `FixtureDestination.TEST_FIXTURES` requires Android test fixtures to be enabled. Fixtures never enter production resources. Include patterns preserve paths relative to `sourceDirectory`.

Pack names match Android build types. Every enabled build type requires a registration when packs exist. Each pack requires Kotlin, Android JNI, and host JNI subdirectories. Subdirectories must remain inside the producer directory. Host JNI enters the host-test runtime classpath directly. It does not pass through Java resource processing. The host subtree must retain the resource paths that the native loader expects. BoltFFI 0.31 writes `desktopJniLibs/<host>/<library>` under each Android output directory. Hosts include `linux-x86_64`, `darwin-arm64`, and `darwin-x86_64`. The release overlay changes the output root, not this subtree. Staging uses `desktopJniLibs` as its root and retains each host directory.

Each requested producer runs `moon run <moonTarget>` in `workspaceDirectory` through injected process operations. Moon owns producer caching, toolchain inputs, and output restoration. The adapter never invokes Cargo or BoltFFI. Gradle staging uses task providers and sync semantics. Missing directories and empty output selections fail explicitly. Staging deletes obsolete files and preserves timestamps when files do not change. Staging outputs live under `build/generated/momokaya/{generators,packs}/<registration>/<kind>`.

## Evaluated model contract

The adapter registers `ee.momokaya.gradle.NativeProducerModel` through Gradle's injected `ToolingModelBuilderRegistry`. Version 1 is a serializable Java interface. Its immutable snapshots contain strings, lists, and a version number. Paths are absolute paths in the evaluated project. Optional resource subdirectories, selected packs, and test-fixture components can be null.

Each module reports its project path, project directory, and workspace directory. Generator records contain registration names, Moon targets, source directories, Kotlin includes, fixture includes, fixture destinations, and resource subdirectories. Pack records contain registration names, Moon targets, source directories, and Kotlin, Android JNI, and host JNI subdirectories. Variant records contain actual variant names, build types, selected packs, enabled host tests, test-fixture components, and routes. Disabled variants do not appear.

The adapter records each route at its existing AGP source or host-classpath attachment. Routes identify the registration kind, registration name, component, output kind, stage task, and producer task. Output kinds are `kotlin`, `android-resources`, `test-resources`, `test-fixture-resources`, `android-jni`, and `host-jni`. The query reads each configured stage task's source directory, include patterns, and destination. It also reads each configured producer task's workspace directory and arguments. These values expose later task overrides independently of the registration values. The model does not certify their agreement.

A Tooling API build action can query project inventory and request the model for each module. A module without the adapter returns no model. Configuration errors remain failures. The client must reject missing required modules, absent required models, and unsupported versions. The client must omit `forTasks` entirely. An empty task selection runs default tasks. Model queries do not execute producer, staging, application, or test tasks. Included-build compilation can run to load the adapter. It is a configuration prerequisite, not application or native acceptance.

Normal builds retain configuration-cache compatibility. Tooling model queries do not claim configuration-cache reuse. This model does not activate consumer inspection. Public-source admission and independent expected contracts belong to the dependent inspection client.

## Focused checks

From the repository root, run:

```sh
ANDROID_HOME="$HOME/Android/Sdk" template/apps/android/gradlew \
  -p template/apps/android/build-logic ktlintCheck test --max-workers=2

git diff --check
```

The TestKit fixtures require Python 3, JDK 21, Android SDK 37, and build tools 37.0.0. They use temporary Moon producers. They do not compile Rust, load real native libraries, or start devices. Two identical assembly and host-test requests must reuse configuration cache with `--configuration-cache-problems=fail`. A separate fixture resolves the plugin through an included build without TestKit classpath injection. Task-free Tooling API fixtures query single-module and multi-module builds through the same included-build mechanism. They check actual routes, configured task overrides, absent models, missing modules, default-task sentinels, and absent producer outputs.

## API evidence

BoltFFI 0.31.0 defines the desktop output in [`Config::android_kotlin_desktop_pack_output`](https://github.com/boltffi/boltffi/blob/2006d8f742e29a1b023fe92532fcadf678d6e399/boltffi_cli/src/config/mod.rs#L657-L659). [`compile_jni_library_with_layout`](https://github.com/boltffi/boltffi/blob/2006d8f742e29a1b023fe92532fcadf678d6e399/boltffi_cli/src/pack/java/link.rs#L445-L453) adds the canonical host directory. [`load_with_overlay`](https://github.com/boltffi/boltffi/blob/2006d8f742e29a1b023fe92532fcadf678d6e399/boltffi_cli/src/config/mod.rs#L84-L115) merges the release output root with the base configuration.

The implementation follows the public generated-source and host-test APIs:

- [AGP 9.4.1 sources](https://dl.google.com/dl/android/maven2/com/android/tools/build/gradle-api/9.4.1/gradle-api-9.4.1-sources.jar): `SourceDirectories.kt`, `Sources.kt`, and `HostTest.kt`.
- [Android generated-source recipe](https://github.com/android/gradle-recipes/blob/b8bb77693c4d797509a4b9cbafc7f8d50dcb1008/addGeneratedSourceFolder/build-logic/plugins/src/main/kotlin/CustomPlugin.kt#L47-L78): task-provider wiring, not static generated directories.
- [Gradle 9.8 configuration-cache requirements](https://docs.gradle.org/9.8.0/userguide/configuration_cache_requirements.html): injected operations and declared task properties.
- [Gradle 9.8 TestKit](https://docs.gradle.org/9.8.0/userguide/test_kit.html): isolated builds and plugin classpath injection.
- [Tooling model builder](https://docs.gradle.org/9.8.0/javadoc/org/gradle/tooling/provider/model/ToolingModelBuilder.html): immutable model snapshots and client interfaces.
- [Tooling model registry](https://docs.gradle.org/9.8.0/javadoc/org/gradle/tooling/provider/model/ToolingModelBuilderRegistry.html): supported constructor injection.
- [Task selection in build actions](https://docs.gradle.org/9.8.0/userguide/tooling_api.html#sec:embedding_action_tasks): omitted task selection skips execution.
- [Configuration cache and IDE sync](https://docs.gradle.org/9.8.0/userguide/configuration_cache.html#config_cache:ide): model synchronization does not use this cache.

The existing template app script supplies the staging exemplar. This included build replaces its generic adapter responsibility, not its application policy. Direct Rust plugins and executable-hook extensions are outside this contract. Consumer wiring belongs to a separate integration change.

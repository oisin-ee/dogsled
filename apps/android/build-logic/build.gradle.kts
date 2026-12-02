import java.io.File

plugins {
    `kotlin-dsl`
    `java-gradle-plugin`
    id("org.jlleitschuh.gradle.ktlint") version "14.2.0"
}

group = "ee.momokaya"

kotlin {
    jvmToolchain(21)
}

dependencies {
    implementation("com.android.tools.build:gradle:9.4.1")
    testImplementation(gradleTestKit())
    testImplementation("junit:junit:4.13.2")
}

gradlePlugin {
    plugins {
        create("nativeProducers") {
            id = "ee.momokaya.native-producers"
            implementationClass = "ee.momokaya.gradle.NativeProducersPlugin"
        }
    }
}

val testProducerBin = layout.buildDirectory.dir("test-producer-bin")
val prepareTestProducers =
    tasks.register<Sync>("prepareTestProducers") {
        from("src/test/resources/producers")
        into(testProducerBin)
        filePermissions { unix("rwxr-xr-x") }
    }

tasks.test {
    dependsOn(prepareTestProducers)
    environment("PATH", testProducerBin.get().asFile.absolutePath + File.pathSeparator + providers.environmentVariable("PATH").get())
    maxParallelForks = 1
    systemProperty("buildLogicDirectory", layout.projectDirectory.asFile.absolutePath)
    systemProperty("gradleInstallation", gradle.gradleHomeDir!!.absolutePath)
    systemProperty(
        "org.gradle.testkit.dir",
        layout.buildDirectory
            .dir("tmp/test/work/.gradle-test-kit")
            .get()
            .asFile.absolutePath,
    )
    systemProperty("nestedGradleOffline", gradle.startParameter.isOffline)
}

package ee.momokaya.gradle;

import java.io.Serializable;
import java.util.List;

/** Evaluated adapter configuration. Paths are absolute; no Gradle objects cross this boundary. */
public interface NativeProducerModel extends Serializable {
    int VERSION = 1;

    int getVersion();
    String getProjectPath();
    String getProjectDirectory();
    String getWorkspaceDirectory();
    List<Generator> getGenerators();
    List<Pack> getPacks();
    List<Variant> getVariants();

    interface Generator extends Serializable {
        String getName();
        String getMoonTarget();
        String getSourceDirectory();
        List<String> getKotlinIncludes();
        List<String> getFixtureIncludes();
        String getFixtureDestination();
        /** Null when Android resources are not selected. */
        String getResourceSubdirectory();
    }

    interface Pack extends Serializable {
        String getName();
        String getMoonTarget();
        String getSourceDirectory();
        String getKotlinSubdirectory();
        String getAndroidJniSubdirectory();
        String getHostJniSubdirectory();
    }

    interface Variant extends Serializable {
        String getName();
        String getBuildType();
        /** Null when the module has no pack registrations. */
        String getSelectedPack();
        List<String> getHostTests();
        /** Null when test fixtures are disabled. */
        String getTestFixtures();
        List<Route> getRoutes();
    }

    interface Route extends Serializable {
        /** "generator" or "pack". */
        String getRegistrationKind();
        String getRegistration();
        String getComponent();
        /** "kotlin", "android-resources", "test-resources", "test-fixture-resources", "android-jni", or "host-jni". */
        String getKind();
        String getStageTaskPath();
        String getSourceDirectory();
        List<String> getIncludes();
        String getDestination();
        String getProducerTaskPath();
        String getProducerWorkspaceDirectory();
        List<String> getProducerArguments();
    }
}

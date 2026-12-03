package ee.momokaya.gradle;

import java.util.List;

public record DefaultNativeProducerModel(
        String getProjectPath,
        String getProjectDirectory,
        String getWorkspaceDirectory,
        List<NativeProducerModel.Generator> getGenerators,
        List<NativeProducerModel.Pack> getPacks,
        List<NativeProducerModel.Variant> getVariants) implements NativeProducerModel {
    public DefaultNativeProducerModel {
        getGenerators = List.copyOf(getGenerators);
        getPacks = List.copyOf(getPacks);
        getVariants = List.copyOf(getVariants);
    }

    @Override
    public int getVersion() {
        return VERSION;
    }

    public record Generator(
            String getName,
            String getMoonTarget,
            String getSourceDirectory,
            List<String> getKotlinIncludes,
            List<String> getFixtureIncludes,
            String getFixtureDestination,
            String getResourceSubdirectory) implements NativeProducerModel.Generator {
        public Generator {
            getKotlinIncludes = List.copyOf(getKotlinIncludes);
            getFixtureIncludes = List.copyOf(getFixtureIncludes);
        }
    }

    public record Pack(
            String getName,
            String getMoonTarget,
            String getSourceDirectory,
            String getKotlinSubdirectory,
            String getAndroidJniSubdirectory,
            String getHostJniSubdirectory) implements NativeProducerModel.Pack {}

    public record Variant(
            String getName,
            String getBuildType,
            String getSelectedPack,
            List<String> getHostTests,
            String getTestFixtures,
            List<NativeProducerModel.Route> getRoutes) implements NativeProducerModel.Variant {
        public Variant {
            getHostTests = List.copyOf(getHostTests);
            getRoutes = List.copyOf(getRoutes);
        }
    }

    public record Route(
            String getRegistrationKind,
            String getRegistration,
            String getComponent,
            String getKind,
            String getStageTaskPath,
            String getSourceDirectory,
            List<String> getIncludes,
            String getDestination,
            String getProducerTaskPath,
            String getProducerWorkspaceDirectory,
            List<String> getProducerArguments) implements NativeProducerModel.Route {
        public Route {
            getIncludes = List.copyOf(getIncludes);
            getProducerArguments = List.copyOf(getProducerArguments);
        }
    }
}

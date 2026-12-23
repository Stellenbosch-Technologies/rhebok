import { LMStudioClient, type PluginContext } from "@lmstudio/sdk";

declare var process: any;

// LM Studio supplies the plugin client credentials and base URL in the
// environment; the self-registration host is how the app learns about the
// preprocessor this plugin registers.
const clientIdentifier = process.env.LMS_PLUGIN_CLIENT_IDENTIFIER;
const clientPasskey = process.env.LMS_PLUGIN_CLIENT_PASSKEY;
const baseUrl = process.env.LMS_PLUGIN_BASE_URL;

const client = new LMStudioClient({
  clientIdentifier,
  clientPasskey,
  baseUrl,
});

(globalThis as any).__LMS_PLUGIN_CONTEXT = true;

let promptPreprocessorSet = false;
const selfRegistrationHost = client.plugins.getSelfRegistrationHost();

const pluginContext: PluginContext = {
  withPredictionLoopHandler: () => {
    throw new Error("PredictionLoopHandler is not used by this plugin");
  },
  withPromptPreprocessor: (preprocess) => {
    if (promptPreprocessorSet) {
      throw new Error("PromptPreprocessor already registered");
    }
    promptPreprocessorSet = true;
    selfRegistrationHost.setPromptPreprocessor(preprocess);
    return pluginContext;
  },
  withConfigSchematics: () => {
    throw new Error("ConfigSchematics are not used by this plugin");
  },
  withGlobalConfigSchematics: () => {
    throw new Error("GlobalConfigSchematics are not used by this plugin");
  },
  withToolsProvider: () => {
    throw new Error("ToolsProvider is not used by this plugin");
  },
  withGenerator: () => {
    throw new Error("Generator is not used by this plugin");
  },
};

import("../src/index")
  .then(async (module) => module.main(pluginContext))
  .then(() => selfRegistrationHost.initCompleted())
  .catch((error) => {
    console.error("Failed to execute the main function of the plugin.");
    console.error(error);
  });
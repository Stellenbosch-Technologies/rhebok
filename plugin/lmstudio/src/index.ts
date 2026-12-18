import { preprocess } from "./promptPreprocessor";

export async function main(context: {
  withPromptPreprocessor: (register: typeof preprocess) => unknown;
}) {
  context.withPromptPreprocessor(preprocess);
}
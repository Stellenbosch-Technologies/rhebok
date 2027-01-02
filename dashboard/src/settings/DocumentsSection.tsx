import { Group, NumberField, SelectField, TextField, type Ctx } from "./fields";

export function DocumentsSection({ ctx }: { ctx: Ctx }) {
  return (
    <>
      <Group title="PDF files">
        <SelectField ctx={ctx} path="pdf.ocr" options={{ auto: "When a page has no text of its own", off: "Never", force: "For every page" }}
          hint="A scanned page is a picture. OCR reads the words in it." />
        <SelectField ctx={ctx} path="pdf.ocr_engine"
          options={{ auto: "The best one for this computer", vision: "Apple Vision", oar: "oar-ocr", command: "Your own command", http: "Your own endpoint" }}
          hint={<>The best one is Apple Vision on a Mac, and oar-ocr elsewhere. Your own command is set in config.toml only, with the key <code>ocr_command</code>.</>} />
        <div className="settings-row">
          <NumberField ctx={ctx} path="pdf.ocr_min_confidence" hint="From 0 to 1. rhebok leaves out a line of which the engine is less sure." />
          <NumberField ctx={ctx} path="pdf.dpi" hint="How finely a page is drawn for the engine. More is slower." />
          <NumberField ctx={ctx} path="pdf.ocr_timeout_secs" hint="After this, rhebok skips the page. It counts for your own command or endpoint." />
        </div>
        <TextField ctx={ctx} path="pdf.ocr_url" optional hint="Only for your own endpoint. It gets a picture of each scanned page." />
      </Group>
      <Group title="Files for oar-ocr">
        <SelectField ctx={ctx} path="pdf.model_downloads" options={{ "if-missing": "When they are not there", offline: "Never" }} hint="About 31 MB. Apple Vision needs no download." />
        <TextField ctx={ctx} path="pdf.model_dir" optional hint="When this is not set, they stand beside the index." />
        <TextField ctx={ctx} path="pdf.ort_dylib_path" optional hint="When this is not set, rhebok looks in the usual folders. Embedding without Ollama uses this library too." />
      </Group>
    </>
  );
}

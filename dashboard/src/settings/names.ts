import { withCapital } from "../words";
import { inWords, SURFACE_DEFAULT_TIER, TIERS } from "./model";

const NAMES: Record<string, string> = {
  sources: "Folders and files to search",
  ignore: "What to skip",
  index_transcripts: "Read the sessions of your agents",
  index_codex_sessions: "Read the sessions of Codex too",
  index_transcripts_max_age_days: "Oldest session, in days",
  "hook.quality": "Quality",
  "hook.threshold": "Lowest relevance",
  "hook.max_tokens": "Max tokens",
  "mcp.quality": "Quality",
  "mcp.threshold": "Lowest relevance",
  "mcp.max_tokens": "Max tokens",
  "prehook.injector": "Who adds context",
  "prehook.status": "Status line",
  "embed.backend": "Program",
  "embed.ollama_url": "Address of Ollama",
  "embed.model": "Name of the model",
  "embed.dimensions": "Dimensions",
  "embed.prefix_scheme": "Prefixes",
  "embed.keep_alive": "Keep the model loaded for",
  "embed.concurrency": "Requests at the same time",
  "embed.batch": "Passages in one request",
  "embed.chunk_tokens": "Length of a passage, in tokens",
  "embed.contextual": "Add context to each passage",
  "embed.summarize_long_documents": "Summarise long files",
  "embed.long_document_chunks": "Passages in a long file",
  "embed.enrich_model": "Chat model for context and summaries",
  "memory.enabled": "Use memories",
  "memory.lessons_max_tokens": "Max tokens for lessons",
  "memory.min_confidence": "Lowest confidence",
  "memory.duplicate_similarity": "Similarity of a duplicate",
  "memory.max_memories": "Most memories",
  "memory.episode_half_life_days": "Half-life of a past session, in days",
  "memory.episode_decay_floor": "Least weight of a past session",
  "memory.distill_episodes": "Save what was done in each session",
  "memory.distill_after_hours": "Wait after a session, in hours",
  "memory.distill_idle_secs": "Wait after a prompt, in seconds",
  "memory.distill_model": "Chat model for past sessions",
  "pdf.ocr": "Read the text in pictures of pages",
  "pdf.ocr_engine": "OCR engine",
  "pdf.ocr_url": "Address of the OCR endpoint",
  "pdf.ocr_timeout_secs": "Longest wait for a page, in seconds",
  "pdf.ocr_min_confidence": "Lowest confidence of OCR",
  "pdf.dpi": "Sharpness of a page, in dpi",
  "pdf.model_downloads": "Download the OCR models",
  "pdf.model_dir": "Folder of the OCR models",
  "pdf.ort_dylib_path": "ONNX Runtime library",
  "update.check": "Look for new releases",
  "backup.enabled": "Make backups",
  "backup.targets": "Where backups go",
  "backup.include_index": "Back up the index too",
  "backup.encrypt": "Encrypt the backups",
  "backup.keep_generations": "Backups to keep",
  "backup.keep_index": "Copies of the index to keep",
  "backup.key_file": "Key file",
  "backup.s3.bucket": "Bucket",
  "backup.s3.region": "Region",
  "backup.s3.prefix": "Folder in the bucket",
  "backup.s3.profile": "AWS profile",
  "backup.s3.storage_class": "Storage class",
  "backup.drive.folder_id": "Folder id",
  "backup.drive.client_secret_file": "Client secret file",
  "backup.drive.token_file": "Token file",
  "weights.decay.enabled": "Let unused sessions fade",
  "weights.decay.grace_days": "Full weight for, in days",
  "weights.decay.half_life_days": "Half-life after that, in days",
  "weights.decay.floor": "Least weight of a session",
};

export const WEIGHTS = {
  markdown: "Notes",
  pdf: "PDF files",
  web: "Web pages",
  transcript: "Sessions",
  memory: "Memories",
  authority: "Links to a note",
  current: "Status “current”",
  investigating: "Status “investigating”",
  proposed: "Status “proposed”",
  superseded: "Status “superseded”",
};

export const SURFACES = { hook: "Prompt hook", mcp: "Searches by your agent" };

const PLACES: [string, string][] = [
  ["hook.", "prompt hook"],
  ["mcp.", "searches by your agent"],
  ["budget_ms.", "time limit"],
  ["backup.s3.", "Amazon S3"],
  ["backup.drive.", "Google Drive"],
  ["pdf.", "PDF files"],
];

export const sentence = (text: string) => (/^[a-z]+ /.test(text) ? withCapital(text) : text);

function weightName(path: string): string | undefined {
  const [, key] = path.match(/^(?:hook\.|mcp\.)?weights\.([a-z]+)$/) ?? [];
  return key in WEIGHTS ? `Weight of: ${WEIGHTS[key as keyof typeof WEIGHTS]}` : undefined;
}

export function nameOf(path: string): string | undefined {
  const tier = path.match(/^budget_ms\.(.+)$/)?.[1];
  if (tier && (TIERS as readonly string[]).includes(tier)) return withCapital(tier);
  return NAMES[path] ?? weightName(path);
}

export function fullNameOf(path: string): string | undefined {
  const name = nameOf(path);
  const place = PLACES.find(([start]) => path.startsWith(start))?.[1];
  return name && place ? `${name}, ${place}` : name;
}

export function valueInWords(path: string, value: unknown): string {
  const surface = path.match(/^(hook|mcp)\.quality$/)?.[1] as keyof typeof SURFACE_DEFAULT_TIER | undefined;
  if (!surface) return inWords(value);
  const tier = value ?? SURFACE_DEFAULT_TIER[surface];
  return typeof tier === "number" && TIERS[tier] ? `${tier}, ${TIERS[tier]}` : inWords(value);
}

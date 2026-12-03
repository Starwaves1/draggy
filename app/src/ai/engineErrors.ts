import registry from "../../../shared/errors/registry.json";
import { translate } from "../i18n";
import { translations } from "../translations";

const DOCS = "https://docs.draggy.org";
const ERRORS: Record<string, string | { none: string }> = registry.errors;

/** The entry a registry key links to. None while the key waits for its entry (`todo`) or needs none. */
export function slugFor(key: string): string | undefined {
  const value = ERRORS[key];
  return typeof value === "string" ? value : undefined;
}

/** The phrases llama.cpp prints. Only the image, tool-call and missing-file ones have been seen in Draggy's logs. */
export const BY_TEXT: ReadonlyArray<{ pattern: RegExp; key: string }> = [
  { pattern: /image input is not supported/i, key: "engineImageNotSupported" },
  { pattern: /exceeds? the available context size|context size has been exceeded/i, key: "engineContextTooLong" },
  { pattern: /failed to parse (messages|tool call)/i, key: "engineToolCallUnreadable" },
  // The whole message: "error loading model" in a failed load must not match.
  { pattern: /^\s*loading model\.?\s*$/i, key: "engineModelStillLoading" },
  { pattern: /out of memory|failed to allocate|cudaMalloc|OutOfDeviceMemory|OutOfHostMemory/i, key: "engineOutOfMemory" },
  { pattern: /unknown model architecture/i, key: "engineUnsupportedArchitecture" },
  { pattern: /invalid magic characters|not within the file bounds|model is corrupted or incomplete/i, key: "engineDamagedModelFile" },
  { pattern: /failed to load GGUF split|failed to open GGUF file/i, key: "engineMissingModelFile" },
  { pattern: /couldn't bind HTTP server socket|address already in use/i, key: "enginePortInUse" },
];

/** What the main process and the gateway name their failures, so nothing has to parse their English.
 * A kind missing here is shown in its own words, with the unknown-error article. */
export const BY_KIND: Record<string, string> = {
  "load-timeout": "engineLoadTimeout",
  "stopped-loading": "engineStoppedLoading",
  "parts-missing": "engineModelPartsMissing",
  "another-model": "engineAnotherModelStarted",
  "engine-missing": "missingGgufEngine",
  "port-in-use": "enginePortInUse",
  "colibri-nomem": "engineColibriNoMemory",
  "colibri-io": "engineColibriDiskRead",
  "colibri-format": "engineColibriFormat",
  "colibri-unsupported": "engineColibriUnsupported",
  "colibri-blocked": "engineColibriBlocked",
  "provider-unreachable": "providerUnreachable",
  "provider-invalid-key": "providerInvalidKey",
  "provider-no-credit": "providerNoCredit",
  "provider-rate-limited": "providerRateLimited",
  "provider-model-not-found": "providerModelNotFound",
  "provider-tools-unsupported": "providerToolsUnsupported",
  "provider-context-too-long": "providerContextTooLong",
  "provider-refused": "providerRefused",
  "provider-region-unavailable": "providerRegionUnavailable",
  "provider-unknown-error": "providerUnknownError",
  "account-signed-out": "accountSignedOut",
  "account-limit-reached": "accountLimitReached",
  "account-runtime-unavailable": "accountRuntimeUnavailable",
};

/** A plan's reset in the reader's own clock; a day name only when it is not today. */
function resetTime(language: string, resetsAt: string | undefined): string | null {
  const seconds = Number(resetsAt);
  if (!resetsAt || !Number.isFinite(seconds) || seconds <= 0) return null;
  const when = new Date(seconds * 1000);
  const today = when.toDateString() === new Date().toDateString();
  const format: Intl.DateTimeFormatOptions = today ? { hour: "numeric", minute: "2-digit" } : { weekday: "long", hour: "numeric", minute: "2-digit" };
  return new Intl.DateTimeFormat(language, format).format(when);
}

export interface EngineResult {
  error?: string;
  kind?: string;
  params?: Record<string, string>;
}

interface Options {
  /** Chat renders markdown, so the link there is a real one; elsewhere it is the bare address. */
  markdown?: boolean;
}

const languageNow = () =>
  typeof document !== "undefined" ? document.documentElement.lang || "en" : "en";

function say(language: string, key: string, params: Record<string, string> = {}): string {
  return translate(language, key).replace(/\{(\w+)\}/g, (_, name) => params[name] ?? "");
}

/** The entry for a failure on the docs' error page, in the reader's language when the docs have one, English otherwise. */
export function articleUrl(slug: string, language: string): string {
  const folder = language !== "en" && translations[language] ? `${language}/` : "";
  return `${DOCS}/${folder}error#${slug}`;
}

function withArticle(message: string, slug: string, language: string, options: Options): string {
  const url = articleUrl(slug, language);
  return options.markdown
    ? `${message} [${say(language, "engineErrorLink")}](${url})`
    : `${message} ${url}`;
}

/** `message` with the link to the entry the registry names for `key`, or as it is when there is none yet. */
export function linked(message: string, key: string, options: Options = {}): string {
  const slug = slugFor(key);
  return slug ? withArticle(message, slug, languageNow(), options) : message;
}

/** Whether `text` already links to the docs, as engineFailure's lines do. */
export const hasArticle = (text: string) => text.includes(`${DOCS}/`);

/** Text Draggy did not write, shown at `site`, with the link for `show:<site>`. Text that already links stays as it is. */
export function failureText(site: string, raw: unknown, options: Options = {}): string {
  const text = raw instanceof Error ? raw.message : String(raw ?? "");
  return hasArticle(text) ? text : linked(text, `show:${site}`, options);
}

function known(text: string) {
  return BY_TEXT.find(({ pattern }) => pattern.test(text)) ?? null;
}

/** What to show for a failure of the engine, in the reader's language with a link to the article on it. */
export function engineFailure(source: string | EngineResult | null | undefined, options: Options = {}): string {
  const language = languageNow();
  const result: EngineResult = typeof source === "string" ? { error: source } : (source ?? {});
  const text = String(result.error ?? "").trim();
  const params = result.params ?? {};
  const sayLinked = (key: string, registryKey: string, values: Record<string, string> = {}) =>
    linked(say(language, key, values), registryKey, options);

  if (result.kind && BY_KIND[result.kind]) {
    let key = BY_KIND[result.kind];

    // A crash whose last words are a known cause is that cause, not the generic crash.
    if (result.kind === "stopped-loading") {
      const cause = known(`${params.log ?? ""}\n${params.reason ?? ""}`);
      if (cause) return sayLinked(cause.key, `t:${cause.key}`);
    }

    const detail = params.reason ? `: ${params.reason}` : "";
    // A provider's failure names the provider, so "Claude (plan)" and "Anthropic (API key)" are never confused.
    const provider = params.provider || say(language, "providerFallbackName");
    const time = result.kind === "account-limit-reached" ? resetTime(language, params.resetsAt) : null;
    if (time) key = "accountLimitReachedUntil";
    return sayLinked(key, `kind:${result.kind}`, { ...params, detail, provider, text, time: time ?? "" });
  }

  if (!text) return sayLinked("engineWouldNotStart", "t:engineWouldNotStart");

  const match = known(text);
  if (match) return sayLinked(match.key, `t:${match.key}`);

  // Unrecognised: the engine's own words stay, since hiding them leaves nothing to search for.
  return sayLinked("engineUnknownProblem", "t:engineUnknownProblem", { text });
}

/** Image engine failures by code (or setup kind): the message key. The registry names the article as `code:<code>`. */
export const IMAGE_ERRORS: Record<string, string> = {
  E_VRAM: "imageErrorMemory",
  E_ENGINE_MISSING: "imageErrorNoEngine",
  E_ENGINE_START: "imageErrorEngineStart",
  E_LOAD_TIMEOUT: "imageErrorLoadTimeout",
  E_CRASH: "imageErrorCrash",
  "missing-library": "imageErrorMissingLibrary",
  "unsupported-cpu": "imageErrorUnsupportedCpu",
  "unsupported-platform": "imageErrorUnsupportedPlatform",
  "download-failed": "imageErrorEngineDownload",
  E_MODEL_MISSING: "imageErrorNoModel",
  E_MODEL_HASH: "imageErrorModelDamaged",
  E_BUSY: "imageErrorBusy",
  E_EXISTS: "imageErrorExists",
  E_PATH: "imageErrorPath",
  E_LORA: "imageErrorLora",
  E_INIT_IMAGE: "imageErrorStartImage",
};

/** What to show for an image job or engine setup that failed, in the reader's language. */
export function imageFailure(
  result: { code?: string; kind?: string; error?: string; params?: Record<string, string> },
  options: Options = {},
): string {
  const language = languageNow();
  const code = IMAGE_ERRORS[result.code ?? ""] ? result.code : IMAGE_ERRORS[result.kind ?? ""] ? result.kind : undefined;
  const params = { ...(result.params ?? {}), reason: result.params?.reason || result.error || "" };

  // A cloud image model's codes have no message of their own; the registry may still name their article.
  if (!code) return linked(say(language, "imageErrorFailed", { reason: String(result.error ?? "").trim() }), `code:${result.code}`, options);
  return linked(say(language, IMAGE_ERRORS[code], params), `code:${code}`, options);
}

/** The engine started and then could not be connected to. */
export function engineUnreachable(options: Options = {}): string {
  return linked(say(languageNow(), "engineUnreachable"), "t:engineUnreachable", options);
}

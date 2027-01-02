import { useEffect, useRef, useState, type ReactNode } from "react";
import type { ConfigState, EmbedEndpointChange, FieldError } from "../api";
import { Confirm, Status } from "../components";
import { Press } from "../Press";
import { describedBy, FieldFrame } from "./fields";
import { useNextFocus } from "./focus";
import { fieldId } from "./model";

export type ChangeEndpoint = (change: EmbedEndpointChange) => Promise<FieldError[] | null>;

export function overrideFor(state: ConfigState, setting: string): string | null {
  return state.env_overrides.find((o) => o.setting === setting)?.variable ?? null;
}

function Override({ by }: { by: string | null }) {
  return by && <p>The environment sets this with <code>{by}</code>, and that counts before what is saved. So you cannot change it here.</p>;
}

type FieldProps = {
  path: string;
  name: string;
  variable: string;
  value: string;
  placeholder: string;
  hint: ReactNode;
  override: string | null;
  locked: boolean;
  errors: FieldError[];
  onChange: (value: string) => void;
};

function EndpointField({ path, name, variable, value, placeholder, hint, override, locked, errors, onChange }: FieldProps) {
  const id = `${fieldId(path)}-control`;
  return (
    <FieldFrame path={path} technical={variable} head={<label className="field-name" htmlFor={id}>{name}</label>} hint={hint} errors={errors} blocking={errors}>
      <Override by={override} />
      <input id={id} name={path} className="base-field settings-text" value={value} onChange={(e) => onChange(e.target.value)} disabled={locked || override !== null}
        placeholder={placeholder} spellCheck={false} autoCapitalize="off" aria-describedby={describedBy(path)} aria-invalid={errors.length > 0} />
    </FieldFrame>
  );
}

type TokenProps = {
  isSet: boolean;
  isNeeded: boolean;
  isReplacing: boolean;
  token: string;
  override: string | null;
  locked: boolean;
  errors: FieldError[];
  onReplace: (isReplacing: boolean) => void;
  onToken: (token: string) => void;
  onClear: () => void;
};

const TOKEN = "embed.token";

function TokenField({ isSet, isNeeded, isReplacing, token, override, locked, errors, onReplace, onToken, onClear }: TokenProps) {
  const [isClearing, setIsClearing] = useState(false);
  const field = useRef<HTMLInputElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const focusNext = useNextFocus();
  const replace = (next: boolean) => {
    onReplace(next);
    focusNext(() => (next ? field.current : button.current));
  };
  const clear = () => {
    setIsClearing(false);
    onClear();
    focusNext(() => document.getElementById(fieldId(TOKEN)));
  };
  return (
    <FieldFrame
      path={TOKEN}
      technical="RHEBOK_EMBED_TOKEN"
      head={<span className="field-name">Token</span>}
      tags={<Status is={isSet ? "done" : "ready"} testid="token-state">{isSet ? "Saved" : "Not set"}</Status>}
      hint={`rhebok keeps it in the env file. This page never shows a token that is saved.${isSet && isNeeded ? " You can remove it when rhebok does not use the endpoint any more." : ""}`}
      errors={errors}
      blocking={errors}
    >
      <Override by={override} />
      {isReplacing && (
        <div className="settings-add">
          <input ref={field} type="password" name={TOKEN} className="base-field" value={token} onChange={(e) => onToken(e.target.value)} disabled={locked}
            autoComplete="off" placeholder="The new token" aria-label="New token" aria-describedby={describedBy(TOKEN)} aria-invalid={errors.length > 0} />
          <button type="button" className="base-button" onClick={() => replace(false)} disabled={locked}>Cancel<span className="unseen"> the new token</span></button>
        </div>
      )}
      {!override && !isReplacing && (
        <div className="acts">
          <button type="button" ref={button} className="base-button" onClick={() => replace(true)} disabled={locked}>{isSet ? "Replace the token" : "Set token"}</button>
          {isSet && !isNeeded && <button type="button" className="base-button" aria-expanded={isClearing} onClick={() => setIsClearing(!isClearing)} disabled={locked}>Remove the token</button>}
        </div>
      )}
      {isClearing && !isReplacing && (
        <Confirm title="Remove the token?" yes="Remove it" no="Keep it" isBusy={locked} onYes={clear} onNo={() => setIsClearing(false)}>
          rhebok cannot show it to you again. To use the endpoint later you need the token from its owner.
        </Confirm>
      )}
    </FieldFrame>
  );
}

export function RemoteEndpoint({ state, locked, onChange }: { state: ConfigState; locked: boolean; onChange: ChangeEndpoint }) {
  const [url, setUrl] = useState(state.endpoint.url ?? "");
  const [model, setModel] = useState(state.endpoint.model ?? "");
  const [replacing, setReplacing] = useState(false);
  const [token, setToken] = useState("");
  const [errors, setErrors] = useState<FieldError[]>([]);
  const [saved, setSaved] = useState<string | null>(null);
  const saveButton = useRef<HTMLButtonElement>(null);
  const focusNext = useNextFocus();
  useEffect(() => {
    setUrl(state.endpoint.url ?? "");
    setModel(state.endpoint.model ?? "");
  }, [state.endpoint.url, state.endpoint.model]);
  const urlOverride = overrideFor(state, "endpoint.url");
  const modelOverride = overrideFor(state, "endpoint.model");
  const modelChanged = state.endpoint.model !== null && model.trim() !== state.endpoint.model;

  const submit = async (change: EmbedEndpointChange, done: string, next: () => HTMLElement | null | undefined) => {
    setSaved(null);
    const problems = await onChange(change);
    setErrors(problems ?? []);
    if (!problems) {
      setSaved(done);
      setReplacing(false);
      setToken("");
    }
    focusNext(next);
  };
  const replaceToken = (next: boolean) => {
    setReplacing(next);
    if (!next) setToken("");
  };
  const save = () => {
    const change: EmbedEndpointChange = {};
    if (!urlOverride && url.trim() !== (state.endpoint.url ?? "")) change.url = url.trim() || null;
    if (!modelOverride && model.trim() !== (state.endpoint.model ?? "")) change.model = model.trim() || null;
    if (replacing && token !== "") change.token = token;
    submit(change, "The endpoint is saved in the env file beside config.toml.", () => saveButton.current);
  };
  const edit = (set: (value: string) => void) => (value: string) => {
    setSaved(null);
    set(value);
  };
  const errorsOf = (path: string) => errors.filter((e) => e.path === path);
  return (
    <>
      {state.endpoint.backend !== "remote" && <p className="base-quiet">rhebok does not use an endpoint yet. It does from the moment that you save one here.</p>}
      <EndpointField path="endpoint.url" name="Address of the endpoint" variable="RHEBOK_EMBED_URL" value={url} onChange={edit(setUrl)} placeholder="https://host/v1"
        hint="Any service that answers as OpenAI does at /v1/embeddings." override={urlOverride} locked={locked} errors={errorsOf("endpoint.url")} />
      <EndpointField path="endpoint.model" name="Model at the endpoint" variable="RHEBOK_EMBED_MODEL" value={model} onChange={edit(setModel)} placeholder="text-embedding-model"
        hint={modelChanged ? "If this is another model than the one that made the index, run a full re-index after you save." : "The name that the endpoint has for it."}
        override={modelOverride} locked={locked} errors={errorsOf("endpoint.model")} />
      <TokenField
        isSet={state.secrets[TOKEN] === "set"}
        isNeeded={state.endpoint.backend === "remote"}
        isReplacing={replacing}
        token={token}
        override={overrideFor(state, TOKEN)}
        locked={locked}
        errors={errorsOf(TOKEN)}
        onReplace={replaceToken}
        onToken={edit(setToken)}
        onClear={() => submit({ token: null }, "The token is removed.", () => document.getElementById(fieldId(TOKEN)))}
      />
      <div className="acts">
        <Press hold={saveButton} isOff={locked} onPress={save}>Save endpoint</Press>
        <span role="status">{saved && <><Status is="done">Done</Status> <span className="base-note">{saved}</span></>}</span>
      </div>
    </>
  );
}

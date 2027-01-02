import { useEffect, useId, useState, type ReactNode } from "react";
import type { ConfigState, FieldError, TomlValue } from "../api";
import { Status } from "../components";
import { WithCode } from "../WithCode";
import { useNextFocus } from "./focus";
import { defaultOf, errorsFor, fieldId, inWords, isDefault, valueOf, type Pending } from "./model";
import { nameOf, sentence } from "./names";

export type Ctx = {
  state: ConfigState;
  pending: Pending;
  errors: FieldError[];
  blocking: FieldError[];
  locked: boolean;
  set: (path: string, value: TomlValue | null) => void;
};

const hintId = (path: string) => `${fieldId(path)}-hint`;
const errorsId = (path: string) => `${fieldId(path)}-errors`;
const nameId = (path: string) => `${fieldId(path)}-name`;
const controlId = (path: string) => `${fieldId(path)}-control`;

export const describedBy = (path: string) => `${hintId(path)} ${errorsId(path)}`;

export function Group({ title, path, aside, children }: { title: string; path?: string; aside?: ReactNode; children: ReactNode }) {
  const heading = useId();
  return (
    <section className="part settings-group" aria-labelledby={heading} id={path && fieldId(path)} tabIndex={path ? -1 : undefined}>
      <header className="part-head">
        <h3 className="base-part" id={heading}>{title}</h3>
        {aside && <div className="acts">{aside}</div>}
      </header>
      <div className="settings-fields">{children}</div>
    </section>
  );
}

export function FieldErrors({ id, errors, blocking }: { id?: string; errors: FieldError[]; blocking: FieldError[] }) {
  return (
    <div id={id} role="alert">
      {errors.map((e, place) => {
        const introduced = blocking.some((b) => b.path === e.path && b.message === e.message);
        return (
          <p key={place} className="settings-error" data-status="blocked">
            <span className="base-icon" aria-hidden="true" />
            <span>
              <WithCode>{sentence(e.message)}</WithCode>
              {!introduced && <span className="base-quiet"> (This was in config.toml before.)</span>}
            </span>
          </p>
        );
      })}
    </div>
  );
}

type FrameProps = {
  path: string;
  head: ReactNode;
  tags?: ReactNode;
  defaultWords?: string;
  isChanged?: boolean;
  isLocked?: boolean;
  onReset?: () => void;
  hint?: ReactNode;
  technical?: string;
  errors: FieldError[];
  blocking: FieldError[];
  children?: ReactNode;
};

export function FieldFrame({ path, head, tags, defaultWords, isChanged, isLocked, onReset, hint, technical, errors, blocking, children }: FrameProps) {
  const focusNext = useNextFocus();
  const reset = () => {
    focusNext(() => document.getElementById(fieldId(path)));
    onReset?.();
  };
  return (
    <div id={fieldId(path)} className="settings-field" data-path={path} tabIndex={-1}>
      <div className="settings-field-head">
        {head}
        {isChanged && <Status is="draft">Changed</Status>}
        {tags}
        <span className="settings-default base-note base-quiet">
          {defaultWords !== undefined && <span>Default: {defaultWords}</span>}
          {onReset && (
            <button type="button" className="text-button" onClick={reset} disabled={isLocked}>
              Reset to the default<span className="unseen">: {nameOf(path) ?? path}</span>
            </button>
          )}
        </span>
      </div>
      {children}
      <div className="settings-after base-note">
        <p className="base-quiet"><span id={hintId(path)}>{hint}</span> <code>{technical ?? path}</code></p>
        <FieldErrors id={errorsId(path)} errors={errors} blocking={blocking} />
      </div>
    </div>
  );
}

type FieldProps = { ctx: Ctx; path: string; hint?: ReactNode; defaultWords?: string };

function frameOf({ ctx, path, hint, defaultWords }: FieldProps) {
  return {
    path,
    hint,
    defaultWords: defaultWords ?? inWords(defaultOf(ctx.state, path)),
    isChanged: path in ctx.pending,
    isLocked: ctx.locked,
    onReset: isDefault(ctx.state, ctx.pending, path) ? undefined : () => ctx.set(path, null),
    errors: errorsFor(ctx.errors, path),
    blocking: ctx.blocking,
  };
}

export function NamedField({ children, ...field }: FieldProps & { children: ReactNode }) {
  const { path } = field;
  return (
    <FieldFrame {...frameOf(field)} head={<label className="field-name" htmlFor={controlId(path)}>{nameOf(path)}</label>}>
      {children}
    </FieldFrame>
  );
}

export function GroupedField({ children, role = "group", ...field }: FieldProps & { children: ReactNode; role?: "group" | "radiogroup" }) {
  const { path } = field;
  return (
    <FieldFrame {...frameOf(field)} head={<span className="field-name" id={nameId(path)}>{nameOf(path)}</span>}>
      <div role={role} aria-labelledby={nameId(path)} aria-describedby={describedBy(path)} className="settings-choices">{children}</div>
    </FieldFrame>
  );
}

function controlOf(ctx: Ctx, path: string) {
  return {
    id: controlId(path),
    name: path,
    disabled: ctx.locked,
    "aria-describedby": describedBy(path),
    "aria-invalid": errorsFor(ctx.errors, path).length > 0,
  };
}

const textOf = (v: unknown): string => (v === null || v === undefined ? "" : String(v));

export function NumberInput({ ctx, path, optional, placeholder, label }: { ctx: Ctx; path: string; optional?: boolean; placeholder?: string; label?: string }) {
  const value = valueOf(ctx.state, ctx.pending, path);
  const [text, setText] = useState(textOf(value));
  useEffect(() => {
    const parsed = text.trim() === "" ? null : Number(text);
    if (parsed !== value && !(typeof value === "string" && value === text)) setText(textOf(value));
  }, [value]);
  const push = (raw: string) => {
    setText(raw);
    const trimmed = raw.trim();
    if (trimmed === "") return ctx.set(path, optional ? null : "");
    const n = Number(trimmed);
    ctx.set(path, Number.isFinite(n) ? n : trimmed);
  };
  return (
    <input
      {...controlOf(ctx, path)}
      type="text"
      inputMode="decimal"
      value={text}
      onChange={(e) => push(e.target.value)}
      placeholder={placeholder ?? (optional ? "Not set" : undefined)}
      aria-label={label}
      className="base-field base-tabular settings-number"
    />
  );
}

export function NumberField({ optional, ...field }: FieldProps & { optional?: boolean }) {
  return (
    <NamedField {...field}>
      <NumberInput ctx={field.ctx} path={field.path} optional={optional} />
    </NamedField>
  );
}

export function TextField({ optional, placeholder, toValue = (raw) => raw, ...field }: FieldProps & { optional?: boolean; placeholder?: string; toValue?: (raw: string) => TomlValue }) {
  const { ctx, path } = field;
  return (
    <NamedField {...field}>
      <input
        {...controlOf(ctx, path)}
        type="text"
        value={textOf(valueOf(ctx.state, ctx.pending, path))}
        onChange={(e) => ctx.set(path, optional && e.target.value === "" ? null : toValue(e.target.value))}
        placeholder={placeholder ?? (optional ? "Not set" : undefined)}
        spellCheck={false}
        autoCapitalize="off"
        className="base-field settings-text"
      />
    </NamedField>
  );
}

export function SwitchField(field: FieldProps) {
  const { ctx, path } = field;
  const isOn = valueOf(ctx.state, ctx.pending, path) === true;
  return (
    <FieldFrame
      {...frameOf(field)}
      head={
        <label className="check">
          <input type="checkbox" role="switch" id={controlId(path)} name={path} checked={isOn} onChange={(e) => ctx.set(path, e.target.checked)} disabled={ctx.locked} aria-describedby={describedBy(path)} />
          <span className="field-name">{nameOf(path)}</span>
        </label>
      }
    />
  );
}

type Options = Record<string, string>;

export function SelectField({ options, optional, ...field }: FieldProps & { options: Options; optional?: string }) {
  const { ctx, path } = field;
  const value = textOf(valueOf(ctx.state, ctx.pending, path));
  const isKnown = value in options || (value === "" && optional !== undefined);
  return (
    <NamedField {...field} defaultWords={field.defaultWords ?? options[textOf(defaultOf(ctx.state, path))] ?? optional}>
      <select {...controlOf(ctx, path)} value={value} onChange={(e) => ctx.set(path, e.target.value === "" ? null : e.target.value)} className="base-field settings-text">
        {!isKnown && <option value={value}>{value}</option>}
        {optional !== undefined && <option value="">{optional}</option>}
        {Object.entries(options).map(([option, words]) => <option key={option} value={option}>{words}</option>)}
      </select>
    </NamedField>
  );
}

export function Choice<T extends string>({ legend, name, options, value, onChange, disabled }: { legend: string; name: string; options: Record<T, string>; value: T; onChange: (v: T) => void; disabled?: boolean }) {
  return (
    <fieldset className="field" disabled={disabled}>
      <legend className="field-name">{legend}</legend>
      <div className="checks">
        {(Object.keys(options) as T[]).map((option) => (
          <label key={option} className="check"><input type="radio" name={name} value={option} checked={option === value} onChange={() => onChange(option)} />{options[option]}</label>
        ))}
      </div>
    </fieldset>
  );
}

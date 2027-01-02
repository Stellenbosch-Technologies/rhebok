import type { ReactNode } from "react";
import { Status } from "../components";
import { FieldErrors, Group, GroupedField, NumberField, SwitchField, TextField, type Ctx } from "./fields";
import { listOf } from "./ListField";
import { valueOf } from "./model";

const TARGETS: Record<string, string> = { s3: "Amazon S3", drive: "Google Drive" };

function TargetsField({ ctx }: { ctx: Ctx }) {
  const path = "backup.targets";
  const targets = listOf(valueOf(ctx.state, ctx.pending, path));
  const flip = (t: string, on: boolean) => ctx.set(path, on ? [...targets.filter((x) => x !== t), t] : targets.filter((x) => x !== t));
  return (
    <GroupedField ctx={ctx} path={path} hint="Each place has its own settings below.">
      <div className="checks">
        {Object.entries(TARGETS).map(([target, name]) => (
          <label key={target} className="check"><input type="checkbox" name={path} value={target} checked={targets.includes(target)} onChange={(e) => flip(target, e.target.checked)} disabled={ctx.locked} />{name}</label>
        ))}
      </div>
    </GroupedField>
  );
}

function SecretFact({ name, isThere, children }: { name: string; isThere: boolean; children: ReactNode }) {
  return (
    <div className="settings-fact">
      <span className="field-name">{name}</span>
      <Status is={isThere ? "done" : "ready"}>{isThere ? "There" : "Not there yet"}</Status>
      <p className="base-note base-quiet">{children}</p>
    </div>
  );
}

function TableErrors({ ctx, path }: { ctx: Ctx; path: string }) {
  return <FieldErrors errors={ctx.errors.filter((e) => e.path === path)} blocking={ctx.blocking} />;
}

export function UpdatesSection({ ctx }: { ctx: Ctx }) {
  const { secrets } = ctx.state;
  return (
    <>
      <Group title="Updates">
        <SwitchField ctx={ctx} path="update.check" hint="rhebok looks in the background when a session starts. It installs nothing by itself." />
      </Group>
      <Group title="Backup">
        <SwitchField ctx={ctx} path="backup.enabled" hint={<>A backup holds your settings and your memories, and not your notes. <code>rhebok backup</code> makes one, and <code>rhebok backup schedule</code> makes one at a fixed time.</>} />
        <TargetsField ctx={ctx} />
        <SwitchField ctx={ctx} path="backup.include_index" hint="The index is large, and rhebok can build it again from your notes." />
        <SwitchField ctx={ctx} path="backup.encrypt" hint="Without this, whoever can open the bucket or the folder can read your backups." />
        <div className="settings-row">
          <NumberField ctx={ctx} path="backup.keep_generations" hint="Older ones are deleted." />
          <NumberField ctx={ctx} path="backup.keep_index" hint="Older ones are deleted." />
        </div>
        <TextField ctx={ctx} path="backup.key_file" optional placeholder="Beside the index" defaultWords="beside the index" hint="Keep a copy of this file in another place. Without it nobody can open an encrypted backup." />
        <SecretFact name="Key for the backups" isThere={secrets["backup.key"] === "set"}><code>rhebok backup init</code> makes it. This page never shows it.</SecretFact>
      </Group>
      <Group title="Amazon S3" path="backup.s3">
        <TableErrors ctx={ctx} path="backup.s3" />
        <div className="settings-row">
          <TextField ctx={ctx} path="backup.s3.bucket" hint="The name of the bucket." />
          <TextField ctx={ctx} path="backup.s3.region" hint="Such as eu-west-1." />
          <TextField ctx={ctx} path="backup.s3.prefix" placeholder="rhebok/" defaultWords="rhebok/" hint="The backups go under this." />
          <TextField ctx={ctx} path="backup.s3.storage_class" placeholder="STANDARD_IA" defaultWords="STANDARD_IA" hint="How Amazon keeps the files." />
        </div>
        <TextField ctx={ctx} path="backup.s3.profile" placeholder="default" defaultWords="default" hint={<>The name of a profile in <code>~/.aws/credentials</code>. rhebok takes the keys from there.</>} />
      </Group>
      <Group title="Google Drive" path="backup.drive">
        <TableErrors ctx={ctx} path="backup.drive" />
        <TextField ctx={ctx} path="backup.drive.folder_id" hint={<><code>rhebok backup auth drive</code> makes the folder and prints its id.</>} />
        <TextField ctx={ctx} path="backup.drive.client_secret_file" hint="The JSON file that you download from the Google Cloud console." />
        <TextField ctx={ctx} path="backup.drive.token_file" optional placeholder="Beside the index" defaultWords="beside the index" hint="rhebok keeps its access to your Drive in this file." />
        <SecretFact name="Access to your Drive" isThere={secrets["backup.drive_token"] === "set"}><code>rhebok backup auth drive</code> asks Google for it. This page never shows it.</SecretFact>
      </Group>
    </>
  );
}

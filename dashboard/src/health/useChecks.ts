import { useEffect, useRef, useState } from "react";
import { describeError, getInstall, getLocalEmbed, reasonOf, testEmbedding, type EmbedTest, type InstallState, type LocalEmbed } from "../api";
import { changeAgent, type Outcome } from "../integrations/agents";

type Embed = { isTesting: boolean; result: EmbedTest | null; failure: string | null };

export type Checks = {
  install: InstallState | null;
  failure: string | null;
  local: LocalEmbed | null;
  embed: Embed;
  isAgain: boolean;
  isRunning: boolean;
  isConnecting: boolean;
  connected: Outcome | undefined;
  checkAgain: () => void;
  testEmbed: () => void;
  connect: () => void;
  closeConnected: () => void;
};

const UNTESTED: Embed = { isTesting: false, result: null, failure: null };

const targetOf = (install: InstallState | null): string | null => (install ? JSON.stringify(install.embed) : null);

export function useChecks(active: boolean, onAgentsChanged: () => void): Checks {
  const [install, setInstall] = useState<InstallState | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [local, setLocal] = useState<LocalEmbed | null>(null);
  const [embed, setEmbed] = useState<Embed>(UNTESTED);
  const [isAgain, setIsAgain] = useState(false);
  const [isConnecting, setIsConnecting] = useState(false);
  const [connected, setConnected] = useState<Outcome>();
  const newestLook = useRef(0);
  const newestTest = useRef(0);
  const target = targetOf(install);

  const lookAtProcess = (now: InstallState) =>
    now.embed.backend === "local" ? getLocalEmbed().then(setLocal).catch(() => {}) : setLocal(null);

  const look = async () => {
    const mine = ++newestLook.current;
    const { now, why } = await getInstall().then(
      (now) => ({ now, why: null }),
      (e) => ({ now: null, why: describeError(e) }),
    );
    if (newestLook.current !== mine) return;
    setInstall(now);
    setFailure(why);
    if (now) await lookAtProcess(now);
  };

  const test = async () => {
    const mine = ++newestTest.current;
    setEmbed((old) => ({ ...old, isTesting: true }));
    const answer = await testEmbedding().then(
      (result) => ({ result, failure: null }),
      (e) => ({ result: null, failure: reasonOf(e) }),
    );
    if (install) await lookAtProcess(install);
    if (newestTest.current === mine) setEmbed({ isTesting: false, ...answer });
  };

  useEffect(() => {
    if (!active) return;
    look();
    if (embed.failure !== null || embed.result?.ok === false) test();
  }, [active]);

  useEffect(() => {
    if (!target) return;
    setEmbed(UNTESTED);
    test();
  }, [target]);

  const checkAgain = async () => {
    if (isAgain) return;
    setIsAgain(true);
    await Promise.all([look(), install && test()]);
    setIsAgain(false);
  };

  const connect = async () => {
    setIsConnecting(true);
    setConnected(undefined);
    setConnected(await changeAgent("claude-code", "connect"));
    onAgentsChanged();
    await look();
    setIsConnecting(false);
  };

  const isFirst = failure === null && (install === null || (embed.result === null && embed.failure === null));

  return { install, failure, local, embed, isAgain, isRunning: isAgain || isFirst, isConnecting, connected, checkAgain, testEmbed: test, connect, closeConnected: () => setConnected(undefined) };
}

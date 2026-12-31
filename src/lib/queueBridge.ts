/**
 * The Queue's own window and the main window, talking over a BroadcastChannel.
 *
 * The main window keeps the queue and posts what the panel draws; the Queue's
 * window posts what the user does there, by the name of the action. The state
 * is posted when it changes and when the window asks for it, and the entries,
 * up to 1,000 rows, only go along when they changed or were asked for.
 *
 * The main window holds a lock for as long as it is there: the browser gives
 * it to the Queue's window once the main one is gone, crashed or closed.
 */
import { useEffect, useRef } from "react";

import { getBackend } from "@/ipc/client";
import type { QueueActions, QueueState } from "./queueShell";

const CHANNEL = "rbl.queue";
const MAIN_LOCK = "rbl.queue.main";
/** How long a main window that went away, a reload say, gets to come back. */
const RETURN_MS = 5000;

type ToWindow = { to: "window"; state: Partial<QueueState> };
type ToMain = { to: "main"; hello: true } | { to: "main"; name: string; args: unknown[] };

const isText = (value: unknown) => typeof value === "string";
const isIndex = (value: unknown) => typeof value === "number" && Number.isInteger(value) && value >= 0;
const areIds = (value: unknown) => Array.isArray(value) && value.every(isText);

function isOp(value: unknown): boolean {
  if (typeof value !== "object" || value === null) return false;
  const { kind, ids, at } = value as { kind?: unknown; ids?: unknown; at?: unknown };
  if (kind === "clearPlayed" || kind === "shuffle") return true;
  if (kind === "remove" || kind === "unplayed") return areIds(ids);
  return kind === "move" && areIds(ids) && isIndex(at);
}

/** Every action the window may ask for, and whether its arguments are what it takes. */
const ACTIONS: Readonly<Record<keyof QueueActions, (...args: unknown[]) => boolean>> = {
  change: isOp,
  sort: (column, descending) => isText(column) && typeof descending === "boolean",
  dropTracks: isIndex,
  play: isText,
  dragEntry: (id) => id === null || isText(id),
  toggleKeepFlow: () => true,
  save: isText,
  deleteFiles: areIds,
  rate: (id, stars) => isText(id) && isIndex(stars),
  refuse: isText,
};

/** The main window's side: sends `state` and runs `actions` while `on`. */
export function useQueueWindowLink(on: boolean, state: QueueState, actions: QueueActions): void {
  const send = useRef<((state: QueueState) => void) | null>(null);
  useEffect(() => {
    if (!on) return;
    const channel = new BroadcastChannel(CHANNEL);
    let sent: QueueState | null = null;
    send.current = (next) => {
      const { entries, ...rest } = next;
      const message: ToWindow = { to: "window", state: entries === sent?.entries ? rest : next };
      sent = next;
      channel.postMessage(message);
    };
    channel.onmessage = ({ data }: MessageEvent<ToMain | ToWindow | null>) => {
      if (data?.to !== "main") return;
      if ("hello" in data) {
        if (sent) channel.postMessage({ to: "window", state: sent } satisfies ToWindow);
      } else if (Object.hasOwn(ACTIONS, data.name) && Array.isArray(data.args)) {
        const name = data.name as keyof QueueActions;
        if (ACTIONS[name](...data.args)) (actions[name] as (...args: unknown[]) => void)(...data.args);
      }
    };
    const stop = new AbortController();
    if ("locks" in navigator) {
      navigator.locks.request(MAIN_LOCK, { signal: stop.signal }, () =>
        new Promise<void>((resolve) => { stop.signal.addEventListener("abort", () => resolve()); }),
      ).catch(() => undefined);
    }
    return () => {
      stop.abort();
      send.current = null;
      channel.close();
    };
  }, [on, actions]);
  useEffect(() => { send.current?.(state); }, [on, state, actions]);
}

/**
 * The Queue window's side: asks for the state and hands on each one that comes.
 * `onGone` hears that the main window has gone, and did not come back.
 */
export function connectQueue(onState: (state: QueueState) => void, onGone: () => void): { actions: QueueActions; close: () => void } {
  const channel = new BroadcastChannel(CHANNEL);
  const post = (message: ToMain) => channel.postMessage(message);
  let state: QueueState | null = null;
  let received = 0;
  channel.onmessage = ({ data }: MessageEvent<ToMain | ToWindow | null>) => {
    if (data?.to !== "window") return;
    received += 1;
    // The first one that counts is a whole one: what is left out has not changed.
    if (state === null && data.state.entries === undefined) return;
    state = { ...state, ...data.state } as QueueState;
    onState(state);
  };
  post({ to: "main", hello: true });

  const stop = new AbortController();
  const watch = async () => {
    while (!stop.signal.aborted) {
      await navigator.locks.request(MAIN_LOCK, { signal: stop.signal }, () => undefined);
      const before = received;
      await new Promise((resolve) => setTimeout(resolve, RETURN_MS));
      if (received === before && !stop.signal.aborted) {
        onGone();
        return;
      }
    }
  };
  if ("locks" in navigator) watch().catch(() => undefined);

  const actions = Object.fromEntries(Object.keys(ACTIONS).map((name) =>
    [name, (...args: unknown[]) => post({ to: "main", name, args })])) as unknown as QueueActions;
  return {
    actions,
    close: () => {
      stop.abort();
      channel.close();
    },
  };
}

const PIN_KEY = "rbl.queuePinned";

/** Whether the Queue's window was last set to stay above the others. */
export function loadQueuePinned(): boolean {
  try {
    return localStorage.getItem(PIN_KEY) === "true";
  } catch {
    return false;
  }
}

export function saveQueuePinned(on: boolean): void {
  try {
    localStorage.setItem(PIN_KEY, String(on));
  } catch {
    // The pin still counts for this window; only the next one starts without.
  }
}

/**
 * Asks something the Queue's window started. The question is drawn in the main
 * window, which comes to the front; a pinned Queue window would still cover
 * it, so that one lets go of its pin until there is an answer.
 */
export async function askInMainWindow(ask: () => Promise<unknown>): Promise<void> {
  const backend = await getBackend();
  if (loadQueuePinned()) await backend.pinQueueWindow(false).catch(() => undefined);
  await backend.focusMainWindow().catch(() => undefined);
  try {
    await ask();
  } finally {
    if (loadQueuePinned()) await backend.pinQueueWindow(true).catch(() => undefined);
  }
}

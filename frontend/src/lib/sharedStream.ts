// One live stream per browser, not one per tab. Every open tab used to hold its own
// /api/runs/stream connection, and browsers allow only six HTTP/1.1 connections to a
// host, so a seventh tab hung. Now one tab (the holder of a Web Lock) keeps the
// EventSource and passes each event to the others over a BroadcastChannel; when it
// closes, the next waiting tab takes the lock and opens the stream again, resuming
// after the last event any tab saw. `scope` names the signed-in user, so a tab that
// signs in as someone else never hears the previous user's events.
// Without locks or BroadcastChannel (or in the browser-only web engine, whose stream
// lives inside each tab) every tab keeps its own EventSource, as before.

import { isWebStandalone } from "./api";

export type StreamHandlers = {
  onOpen: () => void;
  onError: () => void;
  events: Record<string, (ev: MessageEvent) => void>;
};

type Note =
  | { kind: "event"; type: string; data: string; id: string }
  | { kind: "open" | "error" | "hello" };

export function openSharedStream(url: string, scope: string, h: StreamHandlers): () => void {
  let closed = false;
  // The browser retries a dropped stream by itself, but gives up for good on an error page, which is what a
  // proxy answers while Ergon is being updated: `reopen` starts a new one.
  const listen = (es: EventSource, reopen: () => void, relay?: (n: Note) => void) => {
    es.onopen = () => { h.onOpen(); relay?.({ kind: "open" }); };
    es.onerror = () => {
      h.onError();
      relay?.({ kind: "error" });
      if (es.readyState === EventSource.CLOSED) setTimeout(() => { if (!closed) reopen(); }, 3000);
    };
    for (const [type, fn] of Object.entries(h.events)) {
      es.addEventListener(type, (ev) => {
        const m = ev as MessageEvent;
        fn(m);
        relay?.({ kind: "event", type, data: String(m.data), id: m.lastEventId });
      });
    }
  };

  if (typeof BroadcastChannel === "undefined" || !navigator.locks || isWebStandalone()) {
    let es: EventSource;
    const open = () => listen((es = new EventSource(url)), open);
    open();
    return () => { closed = true; es.close(); };
  }

  const name = `ergon-runs:${scope}`;
  const channel = new BroadcastChannel(name);
  const abort = new AbortController();
  let es: EventSource | null = null;
  let lastId = "";
  let release = () => {};
  const open = () => {
    es = new EventSource(lastId ? `${url}?since=${encodeURIComponent(lastId)}` : url);
    listen(es, open, (n) => {
      if (n.kind === "event" && n.id) lastId = n.id;
      channel.postMessage(n);
    });
  };

  channel.onmessage = ({ data: n }: MessageEvent<Note>) => {
    if (n.kind === "hello") {
      // A tab just joined: tell it whether the stream is up.
      if (es) channel.postMessage({ kind: es.readyState === EventSource.OPEN ? "open" : "error" });
    } else if (n.kind === "open") h.onOpen();
    else if (n.kind === "error") h.onError();
    else if (n.kind === "event") {
      if (n.id) lastId = n.id;
      h.events[n.type]?.(new MessageEvent(n.type, { data: n.data, lastEventId: n.id }));
    }
  };
  channel.postMessage({ kind: "hello" });

  navigator.locks
    .request(name, { signal: abort.signal }, () => {
      if (closed) return;
      open();
      return new Promise<void>((resolve) => { release = resolve; });
    })
    .catch(() => {}); // AbortError: this tab closed before it became the holder

  return () => {
    closed = true;
    abort.abort();
    es?.close();
    es = null;
    release();
    channel.close();
  };
}

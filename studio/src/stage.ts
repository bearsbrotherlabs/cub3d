import { matches, type Adapter, type Request, type Passive } from "./protocol/index.ts";

export async function mount(url: string, host: HTMLElement = document.body,
  watch?: { signal: AbortSignal; event: (e: Passive) => void }): Promise<Adapter> {
  const origin = new URL(url).origin;
  if (origin === location.origin) throw Error("Stage must have a separate origin");
  const frame = document.createElement("iframe");
  frame.title = "Local stage";
  frame.sandbox.add("allow-scripts", "allow-same-origin");
  frame.src = url;
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(Error("Stage load timed out")), 12000);
    frame.onload = () => { clearTimeout(timer); resolve(); };
    host.append(frame);
  });
  const peer = frame.contentWindow!;
  // Messages from one frame arrive in order. A key event may already be in transit
  // when a new edit is posted. Retire the prior ID on the first new response.
  let latest: Request | undefined, acknowledged: Request | undefined;
  if (watch) addEventListener("message", (event: MessageEvent<unknown>) => {
    if (latest && matches(event, peer, origin, latest)) {
      acknowledged = latest;
      if (event.data.kind === "event") watch.event(event.data);
    } else if (acknowledged && acknowledged !== latest && matches(event, peer, origin, acknowledged) &&
               event.data.kind === "event" && event.data.op === "marker") {
      watch.event(event.data);
    }
  }, { signal: watch.signal });
  return request => new Promise((resolve, reject) => {
    latest = request;
    function end() {
      clearTimeout(timer);
      removeEventListener("message", receive);
    }
    function receive(event: MessageEvent<unknown>) {
      if (!matches(event, peer, origin, request)) return;
      if (event.data.kind === "event" && event.data.op !== "error") return;
      end();
      resolve(event.data);
    }
    const timer = setTimeout(() => {
      end();
      if (latest === request) latest = acknowledged = undefined;
      reject(Error("Stage timed out during " + request.op));
    }, 10000);
    addEventListener("message", receive);
    peer.postMessage(request, origin);
  });
}

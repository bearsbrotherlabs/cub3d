import { matches, type Adapter } from "./protocol/index.ts";

export async function mount(url: string, host: HTMLElement = document.body): Promise<Adapter> {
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
  return request => new Promise((resolve, reject) => {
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
      reject(Error("Stage timed out during " + request.op));
    }, 10000);
    addEventListener("message", receive);
    peer.postMessage(request, origin);
  });
}

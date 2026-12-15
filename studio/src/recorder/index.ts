import type { Patch, Review } from "../protocol/index.ts";

type Entry = { ms: number; kind: string; data: unknown };
type Options = {
  token: string; target: string; canvas?: HTMLCanvasElement; mic: boolean; tabAudio: boolean;
  sample(): object; overrides(): Patch;
  progress(ms: number, marks: number, notice: string): void;
};
export type Bundle = { review: Review; path: string };
const maxBytes = 256 * 1024 * 1024, limit = 300000;

export class Recorder {
  private started = 0;
  private media?: MediaRecorder;
  private streams: MediaStream[] = [];
  private context?: AudioContext;
  private buffer?: CanvasRenderingContext2D;
  private samples: Entry[] = [];
  private events: Entry[] = [];
  private marks = 0;
  private notice = "";
  private size = 0;
  private failure?: Error;
  private path = "";
  private options: Options;

  constructor(options: Options) { this.options = options; }

  private async post(route: string, body: Blob | string = "{}") {
    const reply = await fetch("/api/reviews/" + route, {
      method: "POST", body, headers: { Authorization: "Bearer " + this.options.token },
      signal: AbortSignal.timeout(route.endsWith("/finish") ? 150000 : 20000), redirect: "error"
    });
    const data = await reply.json();
    if (!reply.ok) throw Error(data.error?.message || "Review upload failed");
    return data;
  }
  private elapsed() { return Math.min(limit, Math.round(performance.now() - this.started)); }

  // Copy immediately after WebGL draw, before the browser clears the drawing buffer.
  frame() {
    const source = this.options.canvas, ctx = this.buffer;
    if (!ctx || !source || !source.width || !source.height) return;
    const { width, height } = ctx.canvas;
    const scale = Math.min(width / source.width, height / source.height);
    const w = source.width * scale, h = source.height * scale;
    ctx.clearRect(0, 0, width, height);
    ctx.drawImage(source, (width - w) / 2, (height - h) / 2, w, h);
  }

  private append(channel: Entry[], kind: string, data: unknown) {
    const item = { ms: this.elapsed(), kind, data };
    const bytes = new TextEncoder().encode(JSON.stringify(item)).length;
    if (this.size + bytes > 7 * 1024 * 1024 || channel.length >= 4096) {
      this.notice = "Timeline limit reached";
      this.stop();
      return;
    }
    this.size += bytes;
    channel.push(item);
  }
  event(kind: string, data: unknown) {
    if (this.media?.state !== "recording") return;
    this.append(this.events, kind, data);
    if (kind === "marker") this.options.progress(this.elapsed(), ++this.marks, this.notice);
  }
  stop() {
    if (this.media?.state === "recording") this.media.stop();
  }
  cancel() {
    this.failure = Error("Recording cancelled");
    this.stop();
    this.release();
  }
  private release() {
    for (const stream of this.streams) for (const track of stream.getTracks()) track.stop();
    if (this.context) void this.context.close();
    this.context = undefined;
    this.buffer = undefined;
  }

  async run(): Promise<Bundle> {
    const { canvas, target, mic, tabAudio } = this.options;
    let timer = 0, deadline = 0, bytes = 0, chunks = 0, queued = 0;
    let uploads = Promise.resolve();
    const abort = () => {
      this.cancel();
      if (this.path) void fetch("/api/reviews/" + this.path + "/cancel", {
        method: "POST", keepalive: true, body: "{}", headers: { Authorization: "Bearer " + this.options.token }
      }).catch(() => {});
    };
    addEventListener("pagehide", abort);
    try {
      if (!window.MediaRecorder) throw Error("This browser cannot record WebM");
      let source: MediaStream;
      if (canvas) {
        const buffer = document.createElement("canvas");
        buffer.width = 1280;
        buffer.height = 720;
        this.buffer = buffer.getContext("2d")!;
        source = buffer.captureStream(30);
      } else {
        const constraints = {
          preferCurrentTab: true, selfBrowserSurface: "include", surfaceSwitching: "exclude",
          video: { displaySurface: "browser", width: { max: 1280 }, height: { max: 720 }, frameRate: { max: 30 } },
          audio: tabAudio
        };
        source = await navigator.mediaDevices.getDisplayMedia(constraints);
      }
      this.streams.push(source);
      const [video] = source.getVideoTracks();
      const surface = video.getSettings().displaySurface;
      if (!canvas && surface && surface !== "browser") throw Error("Share the Studio tab to record a scene");
      const audio = source.getAudioTracks();
      const hasTab = audio.length > 0;
      const notices: string[] = [];
      if (!canvas && tabAudio && !hasTab) notices.push("Tab audio unavailable");
      let hasMic = false;
      if (this.failure) throw this.failure;
      if (mic) {
        try {
          const input = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true } });
          this.streams.push(input);
          audio.push(...input.getAudioTracks());
          hasMic = input.getAudioTracks().length > 0;
        } catch { notices.push("Mic unavailable"); }
      }
      this.notice = notices.join(" · ");
      if (this.failure) throw this.failure;
      const output = new MediaStream([video]);
      this.streams.push(output);
      if (audio.length) {
        const context = this.context = new AudioContext();
        const mix = context.createMediaStreamDestination();
        for (const track of audio) context.createMediaStreamSource(new MediaStream([track])).connect(mix);
        output.addTrack(mix.stream.getAudioTracks()[0]);
        await context.resume();
      }
      const mimeType = ["vp9", "vp8"].map(codec => "video/webm;codecs=" + codec + (audio.length ? ",opus" : ""))
        .find(type => MediaRecorder.isTypeSupported(type));
      if (!mimeType) throw Error("WebM VP8/VP9 unavailable");
      const media = this.media = new MediaRecorder(output, { mimeType, videoBitsPerSecond: 4000000, audioBitsPerSecond: 128000 });
      this.path = (await this.post("start")).id;
      if (this.failure) throw this.failure;
      if (video.readyState === "ended") throw Error("Sharing ended before recording");
      video.onended = () => this.stop();
      const stopped = new Promise<void>(resolve => { media.onstop = () => resolve(); });
      media.onerror = () => { this.failure = Error("Media recorder failed"); this.stop(); };
      media.ondataavailable = ({ data }) => {
        if (!data.size || this.failure) return;
        if (bytes + data.size > maxBytes || queued + data.size > 32 * 1024 * 1024) {
          this.failure = Error("Recording or upload backlog exceeded limit");
          this.stop();
          return;
        }
        bytes += data.size;
        queued += data.size;
        // Serialize requests and retry the same sequence if its acknowledgement is lost.
        for (let i = 0; i < data.size; i += 4 << 20) {
          const blob = data.slice(i, i + (4 << 20), "video/webm");
          const route = this.path + "/chunks/" + chunks++;
          uploads = uploads.then(async () => {
            if (this.failure) return;
            try { await this.post(route, blob); }
            catch { if (!this.failure) await this.post(route, blob); }
            queued -= blob.size;
          }).catch(error => { this.failure = error; this.stop(); });
        }
        if (bytes >= maxBytes - (4 << 20)) this.stop();
      };
      media.start(2000);
      this.started = performance.now();
      const sample = () => {
        if (media.state !== "recording") return;
        this.append(this.samples, "sample", this.options.sample());
        this.options.progress(this.elapsed(), this.marks, this.notice);
      };
      sample();
      this.event("patch", this.options.overrides());
      for (const notice of notices) this.event("notice", notice);
      timer = window.setInterval(sample, 200);
      deadline = window.setTimeout(() => this.stop(), limit);
      await stopped;
      const durationMs = this.elapsed(), overrides = this.options.overrides();
      this.release();
      this.options.progress(durationMs, this.marks, "Saving…");
      await uploads;
      if (this.failure) throw this.failure;
      if (!chunks) throw Error("Recorder produced no frames");
      return await this.post(this.path + "/finish", JSON.stringify({
        mode: canvas ? "asset" : "stage", target, durationMs, mic: hasMic, tabAudio: hasTab,
        chunks, bytes, samples: this.samples, events: this.events, overrides
      }));
    } catch (error) {
      this.release();
      if (this.path) await this.post(this.path + "/cancel").catch(() => {});
      throw error;
    } finally {
      clearInterval(timer);
      clearTimeout(deadline);
      removeEventListener("pagehide", abort);
      this.release();
    }
  }
}

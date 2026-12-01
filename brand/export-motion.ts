// Renders the animated SVGs frame by frame, deterministically: each SVG is
// placed inline in a page in the system Chrome, every CSS animation is paused
// and seeked to time t with the Web Animations API, and the frame is
// screenshotted. Then ffmpeg encodes.
//
//   node export-motion.ts <jobs.json>
//
// jobs.json is a list of { mode, input, output, seconds, ... }:
//   mode "video": H.264 mp4, square, size (1080), 30fps, hold [start, end] in seconds
//   mode "gif":   looping gif, square, size (480), 20fps, hold as above
//   mode "strip": `frames` (8) evenly spaced frames side by side, size tall (220)
//   ground: a CSS colour behind the SVG (default transparent)
//
// Run with node, not bun: playwright cannot talk to Chrome over its pipe under
// bun and hangs at launch. One browser serves every job; it is not closed
// gracefully at the end because that alone takes half a minute.

import { chromium } from "playwright-core";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

type Job = {
  mode: "video" | "gif" | "strip";
  input: string;
  output: string;
  seconds: number;
  frames?: number;
  size?: number;
  hold?: [number, number];
  ground?: string;
};

const CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const jobsFile = process.argv[2];
if (!jobsFile) {
  console.error("usage: node export-motion.ts <jobs.json>");
  process.exit(2);
}
const jobs: Job[] = JSON.parse(readFileSync(jobsFile, "utf8"));
const ff = (...args: string[]) => execFileSync("ffmpeg", ["-v", "error", "-y", ...args], { stdio: "inherit" });

const browser = await chromium.launch({ executablePath: CHROME, args: ["--force-color-profile=srgb"] });

for (const job of jobs) {
  const svg = readFileSync(job.input, "utf8");
  const vb = svg.match(/viewBox="([^"]+)"/)![1].split(" ").map(Number);
  const aspect = vb[2] / vb[3];
  const fps = job.mode === "gif" ? 20 : 30;
  const size = job.size ?? (job.mode === "video" ? 1080 : job.mode === "gif" ? 480 : 220);
  const ground = job.ground ?? "transparent";
  // Video and gif are square: a non-square SVG is centred on the ground.
  const W = job.mode === "strip" ? Math.round(size * aspect) : size;
  const H = size;
  const boxW = job.mode === "strip" ? W : Math.round(H * Math.min(1, aspect));
  const boxH = job.mode === "strip" ? H : Math.round(H / Math.max(1, aspect));

  let times: number[];
  if (job.mode === "strip") {
    const k = job.frames ?? 8;
    times = Array.from({ length: k }, (_, i) => (job.seconds * i) / (k - 1));
  } else {
    const [h0, h1] = job.hold ?? [0.5, 1];
    const frames = Math.round(job.seconds * fps);
    times = [
      ...Array(Math.round(h0 * fps)).fill(0),
      ...Array.from({ length: frames + 1 }, (_, i) => (job.seconds * i) / frames),
      ...Array(Math.round(h1 * fps)).fill(job.seconds + 0.05),
    ];
  }

  const page = await browser.newPage({ viewport: { width: W, height: H }, deviceScaleFactor: 1 });
  const sized = svg.replace(/ width="[\d.]+" height="[\d.]+"/, ` width="100%" height="100%"`);
  await page.setContent(
    `<!doctype html><html><body style="margin:0;background:${ground};width:${W}px;height:${H}px;` +
      `display:flex;align-items:center;justify-content:center"><div style="width:${boxW}px;height:${boxH}px">${sized}</div></body></html>`,
  );
  const tmp = mkdtempSync(join(tmpdir(), "motion-"));
  const files: string[] = [];
  for (let f = 0; f < times.length; f++) {
    await page.evaluate((t) => {
      for (const a of document.getAnimations()) {
        a.pause();
        a.currentTime = t * 1000;
      }
    }, times[f]);
    const file = join(tmp, `f${String(f).padStart(4, "0")}.png`);
    await page.screenshot({ path: file, omitBackground: ground === "transparent" });
    files.push(file);
  }
  await page.close();

  if (job.mode === "strip") {
    ff(...files.flatMap((f) => ["-i", f]), "-filter_complex", `hstack=${files.length}`, job.output);
  } else if (job.mode === "video") {
    ff("-framerate", String(fps), "-i", join(tmp, "f%04d.png"), "-c:v", "libx264", "-pix_fmt", "yuv420p",
      "-crf", "22", "-preset", "slow", "-movflags", "+faststart", job.output);
  } else {
    ff("-framerate", String(fps), "-i", join(tmp, "f%04d.png"), "-vf",
      "split[a][b];[a]palettegen=max_colors=96:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle",
      "-loop", "0", job.output);
  }
  rmSync(tmp, { recursive: true, force: true });
  console.log(`${job.output} (${times.length} frames)`);
}
process.exit(0);

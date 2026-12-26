import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";

const root = new URL("../", import.meta.url);
const site = new URL("marketing-website/", root);
const read = (name, from = site) => readFileSync(new URL(name, from), "utf8");
const html = read("index.html");
const tour = read("tour.js");
const all = (text, pattern) => [...text.matchAll(pattern)].map((match) => match[1]);
const ids = all(html, /\sid="([^"]+)"/g);

/** Width and height of a WebP file. */
function size(name) {
  const data = readFileSync(new URL(name, site));
  const kind = data.toString("latin1", 12, 16);
  if (kind === "VP8 ") return [data.readUInt16LE(26) & 0x3fff, data.readUInt16LE(28) & 0x3fff];
  if (kind === "VP8X") return [data.readUIntLE(24, 3) + 1, data.readUIntLE(27, 3) + 1];
  assert.equal(kind, "VP8L", name);
  const bits = data.readUInt32LE(21);
  return [(bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1];
}

test("every file the site uses is there, and every image is used", () => {
  const used = [
    ...all(html, /(?:src|href)="(?:\.\/)?([^"#:]+)"/g),
    ...all(read("styles.css"), /url\("?(?:\.\/)?([^")]+)"?\)/g),
    ...all(html, /oxideck\/(assets\/[^"]+)"/gi),
    ...all(tour, /: "((?:laptop|tablet|phone)-[a-z]+)"/g).map((name) => `assets/${name}.webp`),
    "assets/notify.webp",
  ];
  for (const file of used) assert.ok(existsSync(new URL(file, site)), `${file} is missing`);
  for (const file of readdirSync(new URL("assets/", site)).filter((name) => /\.(webp|jpg|svg)$/.test(name))) {
    assert.ok(used.includes(`assets/${file}`), `${file} is not used`);
  }
});

test("links and labels lead to an element of the page", () => {
  assert.equal(new Set(ids).size, ids.length, "an id is used twice");
  const targets = [
    ...all(html, /href="#([^"]+)"/g),
    ...all(html, /data-copy="([^"]+)"/g),
    ...all(html, /aria-(?:controls|labelledby|describedby)="([^"]+)"/g),
  ];
  assert.ok(targets.length > 10);
  for (const target of targets) assert.ok(ids.includes(target), `#${target} is missing`);
});

test("images have a description and their real size, so the page doesn't jump", () => {
  const images = html.match(/<img\b[^>]*>/g);
  for (const image of images) {
    assert.match(image, /\salt="/, image);
    const source = image.match(/src="(?:\.\/)?([^"]+\.webp)"/)?.[1];
    if (!source) continue;
    const [width, height] = size(source);
    assert.match(image, new RegExp(`width="${width}" height="${height}"`), `${source} is ${width}x${height}`);
  }
});

test("the tour has a caption for every scene", () => {
  assert.equal(all(tour, /(sky): \[/g).length, all(html, /class="(tour-step)[ "]/g).length);
});

test("the downloads have the names that the release workflow publishes", () => {
  const workflow = read(".github/workflows/release.yml", root);
  const files = all(html, /releases\/latest\/download\/([^"]+)"/g);
  assert.deepEqual([...new Set(files)].sort(), ["oxideck.apk", "oxideck_amd64.deb"]);
  for (const file of files) assert.ok(workflow.includes(` ${file}\n`), `${file} is not published`);
});

test("the apps and the website have the same version", () => {
  assert.match(execFileSync(new URL("scripts/version.sh", root).pathname, { encoding: "utf8" }), /^\d+\.\d+\.\d+/);
});

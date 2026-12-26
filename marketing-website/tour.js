// The scroll tour: a laptop, a tablet and a phone with real screenshots, in OxiShell's landscape
// made of code. The captions are plain HTML; this file only adds the picture and moves it.
(() => {
  const tour = document.querySelector("[data-tour]");
  if (!tour || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;

  // A place is [x, y, width, turn x, turn y, turn z]. Zero is the middle of the free space, which is
  // about 1000 wide and 780 high beside the caption, and 1000 by 1000 below it on a narrow screen.
  // `sky` is top, bottom, light and the nearest hill.
  const scenes = [
    {
      sky: ["#140d10", "#8f4420", "#ffe0c4", "#100a0b"],
      wide: { laptop: [-60, -150, 690, -10, 16, 0], tablet: [190, 110, 470, 6, -14, 2], phone: [-300, 130, 178, 4, 14, -3] },
      narrow: { laptop: [-20, -210, 800, -10, 14, 0], tablet: [150, 130, 600, 6, -12, 2], phone: [-330, 130, 250, 4, 12, -3] },
      show: { laptop: "laptop-oxishell", tablet: "tablet-home", phone: "phone-home" },
    },
    {
      sky: ["#2a0f08", "#d0602a", "#fff0d6", "#1a0904"], note: [[-130, -210, 480], [-60, -400, 760]],
      wide: { laptop: [-190, 40, 520, -9, 24, 0], phone: [250, 0, 335, 3, -14, 2] },
      narrow: { laptop: [-260, 60, 620, -9, 22, 0], phone: [150, 60, 420, 3, -10, 2] },
      show: { laptop: "laptop-oxishell", phone: "phone-home" },
    },
    {
      sky: ["#1d1026", "#8a3f6b", "#ffdcec", "#120a18"],
      wide: { laptop: [200, 20, 560, -9, -24, 0], phone: [-220, 0, 335, 3, 14, -2] },
      narrow: { laptop: [260, 60, 620, -9, -22, 0], phone: [-150, 0, 420, 3, 10, -2] },
      show: { laptop: "laptop-oxishell", phone: "phone-reply" },
    },
    {
      sky: ["#06222b", "#1d7f8c", "#d8fbff", "#04161c"],
      wide: { laptop: [-230, -190, 460, -9, 22, 0], tablet: [60, 60, 800, 5, -12, 1] },
      narrow: { laptop: [-150, -300, 560, -9, 18, 0], tablet: [0, 60, 960, 5, -10, 1] },
      show: { laptop: "laptop-oxishell", tablet: "tablet-screen" },
    },
    {
      sky: ["#0e1a33", "#3d62a8", "#dfe9ff", "#08101f"],
      wide: { laptop: [60, -90, 790, -9, -12, 0], phone: [-370, 110, 190, 4, 18, -3] },
      narrow: { laptop: [20, -130, 940, -9, -10, 0], phone: [-330, 190, 240, 4, 16, -3] },
      show: { laptop: "laptop-mirror", phone: "phone-shelf" },
    },
    {
      sky: ["#241505", "#b5771f", "#fff1c9", "#160d03"],
      wide: { laptop: [0, -190, 560, -9, 0, 0], tablet: [230, 140, 500, 6, -16, 2], phone: [-280, 110, 205, 4, 18, -3] },
      narrow: { laptop: [0, -270, 700, -9, 0, 0], tablet: [170, 110, 610, 6, -14, 2], phone: [-330, 110, 270, 4, 14, -3] },
      show: { laptop: "laptop-app", tablet: "tablet-shelf", phone: "phone-shelf" },
    },
    {
      sky: ["#0a2318", "#2f8a5b", "#dcffe9", "#06160f"],
      wide: { laptop: [260, -200, 440, -9, -22, 0], tablet: [-50, 60, 790, 5, 13, -1] },
      narrow: { laptop: [160, -300, 560, -9, -18, 0], tablet: [0, 60, 960, 5, 10, -1] },
      show: { laptop: "laptop-app", tablet: "tablet-files" },
    },
    {
      sky: ["#061c3a", "#2a78bd", "#dcefff", "#041225"],
      wide: { laptop: [-130, -40, 680, -9, 18, 0], phone: [320, 20, 300, 3, -16, 2] },
      narrow: { laptop: [-200, -20, 760, -9, 18, 0], phone: [230, 40, 390, 3, -12, 2] },
      show: { laptop: "laptop-oxishell", phone: "phone-oxishell" },
    },
    {
      sky: ["#140d10", "#a04a20", "#ffffff", "#14161a"],
      wide: { laptop: [0, -140, 700, -10, -10, 0], tablet: [240, 130, 450, 6, -16, 2], phone: [-310, 130, 178, 4, 18, -3] },
      narrow: { laptop: [0, -260, 800, -10, -8, 0], tablet: [160, 60, 600, 6, -14, 2], phone: [-330, 60, 250, 4, 14, -3] },
      show: { laptop: "laptop-app", tablet: "tablet-home", phone: "phone-home" },
    },
  ];
  const WIDTHS = { laptop: 1000, tablet: 900, phone: 400 };

  // Side by side needs room: narrow and upright screens get the caption above the devices.
  // styles.css uses the same condition.
  const stacked = window.matchMedia("(max-width: 50rem), (max-aspect-ratio: 1/1)");
  const header = document.querySelector(".site-header");
  const stage = tour.querySelector(".tour-stage");
  const art = tour.querySelector(".tour-art");
  const steps = [...tour.querySelectorAll(".tour-step")];

  const lerp = (a, b, t) => a + (b - a) * t;
  const clamp = (v, low, high) => Math.max(low, Math.min(high, v));
  const smooth = (t) => { t = clamp(t, 0, 1); return t * t * (3 - 2 * t); };
  const parse = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
  const mix = (a, b, t) => a.map((v, i) => lerp(v, b[i], t));
  const css = (c, alpha = 1) => `rgba(${c.map(Math.round)},${alpha})`;
  const make = (className, parent, tag = "div") => parent.appendChild(Object.assign(document.createElement(tag), { className }));

  scenes.forEach((scene) => { scene.sky = scene.sky.map(parse); });
  const back = make("", art, "canvas").getContext("2d");
  const loadLater = [];
  const picture = (parent, className, name, now) => {
    const image = make(className, parent, "img");
    image.alt = "";
    const load = () => { image.src = `./assets/${name}.webp`; return image.decode().catch(() => {}); };
    if (now) load(); else loadLater.push(load);
    return image;
  };
  const devices = Object.keys(WIDTHS).map((name) => {
    const element = make(`device ${name}`, art);
    if (name === "laptop") make("laptop-deck", element);
    const screen = make("device-screen", element);
    const shots = {};
    for (const { show } of scenes) {
      if (show[name]) shots[show[name]] ??= picture(screen, "", show[name], show === scenes[0].show);
    }
    return { name, element, shots };
  });
  const note = picture(art, "tour-note", "notify", false);
  const front = make("", art, "canvas").getContext("2d");
  if (!back || !front || steps.length !== scenes.length) return art.replaceChildren();
  const rail = make("tour-rail", art);
  const marks = scenes.map(() => make("", make("", rail, "i"), "b"));

  // One after another, and only after the page itself.
  const loadRest = async () => { for (const load of loadLater) await load(); };
  if (document.readyState === "complete") loadRest();
  else window.addEventListener("load", loadRest, { once: true });

  let width, height, spaces, hills, stars, position = 0, goal = 0, running = false, current = -1;

  function resize() {
    width = stage.clientWidth;
    height = stage.clientHeight;
    for (const c of [back, front]) {
      c.canvas.width = width;
      c.canvas.height = height;
    }
    // The room that each caption leaves: its middle, and how large one unit of a place is.
    const top = header.offsetHeight;
    spaces = steps.map((step) => {
      const copy = step.querySelector(".tour-copy");
      if (stacked.matches) {
        const from = copy.offsetTop + copy.offsetHeight + 12, room = height - 64 - from;
        return [width / 2, from + room / 2, Math.min(width / 1000, room / 950)];
      }
      const from = copy.offsetLeft + copy.offsetWidth + 24, room = width * 0.985 - from;
      return [from + room / 2, top + (height - top) * 0.48, Math.min(room / 1000, (height - top) / 830)];
    });
    let seed = 11;
    const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
    // Three ridges, each filled with rows of short bars like code seen from far away.
    hills = [0, 1, 2].map((n) => {
      const span = Math.max(width, 820) * (1.25 + n * 0.35);
      const row = [9, 11, 14][n], base = height * [0.66, 0.78, 0.94][n], swing = height * [0.14, 0.1, 0.05][n];
      const phase = random() * 9, waves = [2.1, 2.8, 2.2][n], bars = [];
      const ridge = (x) => base - swing * (0.55 * Math.sin((x / span) * 6.28 * waves + phase)
        + 0.3 * Math.sin((x / span) * 14.5 * waves + phase * 2) + 0.15 * Math.sin((x / span) * 31 + phase));
      for (let y = height * 0.45; y < height + row; y += row) {
        for (let x = -20; x < span;) {
          const w = 12 + random() * random() * 110;
          if (y > ridge(x + w / 2)) bars.push([x, y, w, row * 0.56, random()]);
          x += w + row * 0.7;
        }
      }
      const strip = document.createElement("canvas"), from = Math.floor(height * 0.45);
      strip.width = Math.ceil(span);
      strip.height = Math.ceil(height * 1.15 - from);
      const c = strip.getContext("2d");
      c.fillStyle = "#fff";
      for (const [x, y, w, h, tone] of bars) {
        c.globalAlpha = 0.035 + tone * tone * 0.13;
        c.fillRect(x, y - from, w, h);
      }
      return { strip, top: from, span, ridge };
    });
    stars = Array.from({ length: 90 }, () => [random() * width, random() * height * 0.6, random()]);
  }

  function drawHill(c, n, [, bottom, , near], drop) {
    const hill = hills[n], shift = -(hill.span - width) * position;
    c.fillStyle = css(mix(bottom, near, [0.45, 0.75, 1][n]));
    c.beginPath();
    c.moveTo(0, height + 2);
    for (let x = 0; x <= width + 12; x += 12) c.lineTo(x, hill.ridge(x - shift) + drop);
    c.lineTo(width + 12, height + 2);
    c.fill();
    c.drawImage(hill.strip, shift, hill.top + drop);
  }

  /** Where something is on the stage in one scene. Nothing if it isn't there. */
  function placed(place, index) {
    if (!place) return null;
    const [cx, cy, unit] = spaces[index], [x, y, w, ...turn] = place;
    return [cx + x * unit, cy + y * unit, w * unit, ...turn];
  }

  /** Between two scenes. Whatever is only in one of them rises in or sinks away. */
  function between(a, b, k) {
    if (!a && !b) return null;
    const away = ([x, y, ...rest]) => [x, y + height * 0.22, ...rest];
    const from = a ?? away(b), to = b ?? away(a);
    return { place: from.map((v, n) => lerp(v, to[n], k)), alpha: a && b ? 1 : smooth(b ? k * 2 - 0.9 : 1 - k * 2) };
  }

  function put(element, natural, found, sway = 0) {
    element.style.visibility = found && found.alpha > 0.002 ? "visible" : "hidden";
    if (!found) return;
    const [x, y, w, rx = 0, ry = 0, rz = 0] = found.place;
    element.style.opacity = found.alpha;
    element.style.transform = `translate(${x}px,${y}px) translate(-50%,-50%) scale(${w / natural}) perspective(2200px) rotateX(${rx}deg) rotateY(${ry + sway}deg) rotateZ(${rz}deg)`;
  }

  function paint() {
    const last = scenes.length - 1, place = position * last;
    const i = Math.min(last - 1, Math.floor(place)), k = smooth((place - i - 0.14) / 0.72);
    const from = scenes[i], to = scenes[i + 1], layout = stacked.matches ? "narrow" : "wide";
    const colours = from.sky.map((c, n) => mix(c, to.sky[n], k)), light = colours[2];
    const weight = (test) => (test(from) ? 1 - k : 0) + (test(to) ? k : 0);

    for (const device of devices) {
      const { name } = device;
      const found = between(placed(from[layout][name], i), placed(to[layout][name], i + 1), k);
      // A slight turn keeps the devices alive while a scene is held.
      put(device.element, WIDTHS[name], found, Math.sin(place * 2 * Math.PI) * 1.4);
      // The next screenshot fades in over the current one while the device is moving.
      const old = from.show[name] ?? to.show[name], next = to.show[name] ?? old;
      const change = old === next ? 1 : smooth((k - 0.3) / 0.4);
      for (const [shot, image] of Object.entries(device.shots)) {
        image.style.opacity = shot === next ? change : shot === old ? 1 : 0;
        image.style.zIndex = shot === next ? 1 : 0;
      }
    }
    const side = layout === "wide" ? 0 : 1;
    const noted = between(placed(from.note?.[side], i), placed(to.note?.[side], i + 1), k);
    put(note, 600, noted);

    let g = back.createLinearGradient(0, 0, 0, height * 0.85);
    g.addColorStop(0, css(colours[0]));
    g.addColorStop(1, css(colours[1]));
    back.fillStyle = g;
    back.fillRect(0, 0, width, height);
    for (const [x, y, size] of stars) {
      if (side && y < height * 0.42) continue;
      back.fillStyle = css(light, 0.12 + size * 0.3);
      back.fillRect(x, y, size * 5 + 2, 2);
    }
    const [gx, gy] = spaces[i].map((v, n) => lerp(v, spaces[i + 1][n], k));
    g = back.createRadialGradient(gx, gy, 0, gx, gy, width * 0.5);
    g.addColorStop(0, css(light, 0.5));
    g.addColorStop(1, css(light, 0));
    back.fillStyle = g;
    back.fillRect(0, 0, width, height);
    drawHill(back, 0, colours, 0);
    drawHill(back, 1, colours, 0);
    front.clearRect(0, 0, width, height);
    drawHill(front, 2, colours, height * 0.14 * (1 - weight((s) => s === scenes[0] || s === scenes[last])));

    marks.forEach((mark, n) => { mark.style.transform = `scaleX(${clamp(place - n + 1, 0, 1)})`; });
    const now = Math.round(place);
    if (now !== current) {
      steps[current]?.classList.remove("is-current");
      steps[current = now].classList.add("is-current");
    }
  }

  function measure() {
    const room = tour.offsetHeight - stage.clientHeight;
    const top = tour.getBoundingClientRect().top;
    goal = clamp(-top / room, 0, 1);
    header.toggleAttribute("data-over-tour", -top < room + stage.clientHeight * 0.6);
  }

  function frame() {
    const rest = goal - position;
    position = Math.abs(rest) < 0.0002 ? goal : position + rest * 0.16;
    paint();
    running = position !== goal;
    if (running) requestAnimationFrame(frame);
  }

  function follow() {
    measure();
    if (!running && position !== goal) {
      running = true;
      requestAnimationFrame(frame);
    }
  }

  function restart() {
    if (!stage.clientWidth || !stage.clientHeight) return;
    resize();
    measure();
    position = goal;
    paint();
  }

  tour.setAttribute("data-enhanced", "");
  restart();
  // Captions change height once the real font is there.
  document.fonts?.ready.then(restart);
  requestAnimationFrame(() => tour.setAttribute("data-ready", ""));
  window.addEventListener("scroll", follow, { passive: true });
  new ResizeObserver(restart).observe(stage);
})();

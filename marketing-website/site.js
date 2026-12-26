const menuToggle = document.querySelector("[data-menu-toggle]");

if (menuToggle) {
  const nav = document.getElementById(menuToggle.getAttribute("aria-controls"));
  const narrowScreen = window.matchMedia("(max-width: 50rem)");

  function setMenuOpen(open, restoreFocus = false) {
    nav.hidden = narrowScreen.matches && !open;
    menuToggle.setAttribute("aria-expanded", String(open));
    if (restoreFocus) menuToggle.focus();
  }

  function syncMenu() {
    menuToggle.hidden = !narrowScreen.matches;
    setMenuOpen(false, narrowScreen.matches && nav.contains(document.activeElement));
  }

  menuToggle.closest(".nav-bar").setAttribute("data-enhanced", "");
  syncMenu();
  narrowScreen.addEventListener("change", syncMenu);

  if (window.ResizeObserver) {
    const header = menuToggle.closest(".site-header");
    const updateScrollPadding = () => {
      document.documentElement.style.setProperty("--header-height", `${header.offsetHeight}px`);
    };
    new ResizeObserver(updateScrollPadding).observe(header);
    updateScrollPadding();
  }

  menuToggle.addEventListener("click", () => setMenuOpen(nav.hidden));

  nav.addEventListener("click", (event) => {
    const link = event.target.closest("a");
    if (!narrowScreen.matches || !link) return;

    setMenuOpen(false);
    if (link.hash && link.getAttribute("href").startsWith("#")) {
      document.getElementById(link.hash.slice(1))?.focus({ preventScroll: true });
    }
  });

  document.addEventListener("click", (event) => {
    if (menuToggle.getAttribute("aria-expanded") !== "true") return;
    if (!nav.contains(event.target) && !menuToggle.contains(event.target)) {
      setMenuOpen(false, nav.contains(document.activeElement));
    }
  });

  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && menuToggle.getAttribute("aria-expanded") === "true") {
      setMenuOpen(false, true);
    }
  });

  const sectionLinks = nav.querySelectorAll('a[href^="#"]');
  function markCurrentSection() {
    sectionLinks.forEach((link) => {
      if (link.hash === window.location.hash) link.setAttribute("aria-current", "location");
      else link.removeAttribute("aria-current");
    });
  }

  markCurrentSection();
  window.addEventListener("hashchange", markCurrentSection);
}

const copyStatus = document.getElementById("status");

if (navigator.clipboard?.writeText) {
  document.querySelectorAll("[data-copy]").forEach((button) => {
    button.hidden = false;
    const command = document.getElementById(button.dataset.copy);

    button.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(command.textContent.trim());
        button.textContent = "Copied";
        button.dataset.copied = "";
        copyStatus.textContent = "Command copied to clipboard.";
      } catch {
        const selection = window.getSelection();
        selection?.selectAllChildren(command);
        button.textContent = "Copy";
        delete button.dataset.copied;
        copyStatus.textContent = selection
          ? "Clipboard access was unavailable. The command is selected for manual copying."
          : "Clipboard access was unavailable. Copy the command manually.";
      }
    });
    button.addEventListener("blur", () => {
      button.textContent = "Copy";
      delete button.dataset.copied;
      copyStatus.textContent = "";
    });
  });
}

// The replay of a request: the phone answers, the laptop goes on.
const demo = document.querySelector("[data-demo]");

if (demo) {
  const part = (name) => demo.querySelector(`[data-demo-${name}]`);
  const line = part("line"), waiting = line.innerHTML, laptop = demo.querySelector(".demo-laptop");
  const buttons = demo.querySelectorAll("[data-demo-answer]");
  const answers = {
    allow: {
      state: "Done", result: "Done",
      text: '  <span class="ok">Applied 42/migrate drop sessions</span>\n\nThe old session tables are gone. All 7 tests still pass.',
    },
    deny: {
      state: "Stopped", result: "Denied",
      text: '  <span class="no">The user denied this from their phone.</span>\n\nI left the tables alone. What should I do instead?',
    },
  };

  function show(answer) {
    laptop.toggleAttribute("data-answer", Boolean(answer));
    line.innerHTML = answer ? answer.text : waiting;
    part("state").textContent = answer ? answer.state : "Needs you";
    part("result").textContent = answer?.result ?? "";
    part("ask").hidden = Boolean(answer);
    part("after").hidden = !answer;
  }

  buttons.forEach((button) => {
    button.disabled = false;
    button.addEventListener("click", () => {
      show(answers[button.dataset.demoAnswer]);
      copyStatus.textContent = line.textContent;
      part("reset").focus({ preventScroll: true });
    });
  });
  part("reset").addEventListener("click", () => {
    show(null);
    copyStatus.textContent = "";
    buttons[1].focus({ preventScroll: true });
  });
}

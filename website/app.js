const INSTALL_TABS = {
  installer: {
    cmd: 'Download RustyRAR-setup-windows-x64 from the latest run: https://github.com/robesthude-eng/rustyrar-rar-create/actions/workflows/rar-ci.yml',
    hint: 'Per-user installer, no admin needed. Artifacts need a GitHub login and expire after 30 days. Open the <a id="direct-installer" href="https://github.com/robesthude-eng/rustyrar-rar-create/actions/workflows/rar-ci.yml">RAR CI workflow</a>.',
  },
  cli: {
    cmd: 'Download rustyrar-windows-x64 from the latest run: https://github.com/robesthude-eng/rustyrar-rar-create/actions/workflows/rar-ci.yml',
    hint: 'Standalone terminal tool (rustyrar.exe). See <a href="#cli">CLI examples below</a>.',
  },
  source: {
    cmd: "git clone https://github.com/robesthude-eng/rustyrar-rar-create.git && cd rustyrar-rar-create/desktop && npm ci && npm run build && cd .. && cargo build --release -p rustyrar-cli",
    hint: "Requires Rust stable, Node.js 20, and Windows 10/11 with MSVC build tools. Run <code>cargo test --workspace</code> to verify.",
  },
};

const cmdEl = document.getElementById("install-cmd");
const hintEl = document.getElementById("install-hint");
const copyBtn = document.getElementById("copy-btn");
const tabs = Array.from(document.querySelectorAll(".tab"));

let activeTab = "installer";

tabs.forEach((btn) => {
  btn.addEventListener("click", () => {
    const key = btn.getAttribute("data-tab");
    if (!key || !INSTALL_TABS[key]) return;
    activeTab = key;
    tabs.forEach((t) => {
      const selected = t === btn;
      t.classList.toggle("is-active", selected);
      t.setAttribute("aria-selected", selected ? "true" : "false");
    });
    cmdEl.textContent = INSTALL_TABS[key].cmd;
    hintEl.innerHTML = INSTALL_TABS[key].hint;
    copyBtn.textContent = "Copy";
  });
});

copyBtn.addEventListener("click", async () => {
  try {
    await navigator.clipboard.writeText(INSTALL_TABS[activeTab].cmd);
    copyBtn.textContent = "Copied";
    window.setTimeout(() => {
      copyBtn.textContent = "Copy";
    }, 1600);
  } catch {
    copyBtn.textContent = "Failed";
  }
});

// Gently hydrate latest release version & GitHub stars (falls back silently when offline)
fetch("https://api.github.com/repos/robesthude-eng/rustyrar-rar-create")
  .then((r) => (r.ok ? r.json() : null))
  .then((repo) => {
    if (!repo || typeof repo.stargazers_count !== "number") return;
    const starsEl = document.getElementById("stars-text");
    if (starsEl) {
      const n = repo.stargazers_count;
      starsEl.textContent = n === 1 ? "1 star" : `${n.toLocaleString()} stars`;
    }
  })
  .catch(() => {});

fetch("https://api.github.com/repos/robesthude-eng/rustyrar-rar-create/releases/latest")
  .then((r) => (r.ok ? r.json() : null))
  .then((rel) => {
    if (!rel || !rel.tag_name) return;
    const verEl = document.getElementById("nav-version");
    if (verEl) {
      verEl.textContent = rel.tag_name;
      if (rel.html_url) verEl.setAttribute("href", rel.html_url);
    }
  })
  .catch(() => {});

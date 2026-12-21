// TermBase Web Interactive Workbench, Honest Multi-OS Benchmarks, USD/MVR Pricing & Portal helpers.

const BENCH_DATA = {
  macos: [
    ['TermBase (Native)', 'Rust + Swift 6 / CoreText', '~180 ms', '48 MB', '94 MB', 'Yes (Zero /tmp)', 'Yes (Air-Gapped)', 'Apache-2.0 Free / $5 Cloud'],
    ['Termius', 'Electron / Chromium', '~1,450 ms', '390 MB', '680 MB', 'No', 'No', 'Proprietary ($10–$30/mo)'],
    ['Tabby', 'Electron / xterm.js', '~1,280 ms', '340 MB', '610 MB', 'No', 'No', 'MIT Open Source'],
    ['Royal TSX', 'Native macOS (Cocoa)', '~240 ms', '85 MB', '145 MB', 'Plugin', 'No', 'Proprietary Paid'],
    ['SecureCRT', 'Native C++ / Qt', '~260 ms', '72 MB', '130 MB', 'No', 'No', 'Proprietary Paid']
  ],
  linux: [
    ['TermBase (Native)', 'Rust + GTK 4 / libadwaita', '~160 ms', '44 MB', '88 MB', 'Yes (Zero /tmp)', 'Yes (Air-Gapped)', 'Apache-2.0 Free / $5 Cloud'],
    ['Termius', 'Electron / Chromium', '~1,520 ms', '410 MB', '710 MB', 'No', 'No', 'Proprietary ($10–$30/mo)'],
    ['Tabby', 'Electron / xterm.js', '~1,310 ms', '360 MB', '635 MB', 'No', 'No', 'MIT Open Source'],
    ['SecureCRT', 'Native C++ / Qt', '~250 ms', '68 MB', '124 MB', 'No', 'No', 'Proprietary Paid']
  ],
  windows: [
    ['TermBase (Native)', 'Rust + C# WinUI 3 AOT', '~290 ms', '58 MB', '104 MB', 'Yes (Zero /tmp)', 'Yes (Air-Gapped)', 'Apache-2.0 Free / $5 Cloud'],
    ['Termius', 'Electron / Chromium', '~1,680 ms', '430 MB', '745 MB', 'No', 'No', 'Proprietary ($10–$30/mo)'],
    ['Tabby', 'Electron / xterm.js', '~1,440 ms', '385 MB', '670 MB', 'No', 'No', 'MIT Open Source'],
    ['SecureCRT', 'Native C++ / Win32', '~240 ms', '62 MB', '118 MB', 'No', 'No', 'Proprietary Paid']
  ]
};

function showDemoTab(id, btn) {
  ['term', 'sftp', 'tunnels'].forEach(k => {
    const el = document.getElementById('demo-' + k);
    if (el) el.style.display = k === id ? 'block' : 'none';
  });
  if (btn && btn.parentElement) {
    btn.parentElement.querySelectorAll('.tab-pill').forEach(p => p.classList.remove('active'));
    btn.classList.add('active');
  }
}

function evalDemoSafeMode() {
  const input = document.getElementById('demo-cmd');
  const out = document.getElementById('demo-safemode-out');
  if (!input || !out) return;
  const cmd = input.value.trim();
  const destructive = /(rm\s+-rf|mkfs|dd\s+of=\/dev|shutdown|reboot|kubectl\s+delete|drop\s+database|terraform\s+destroy)/i;
  if (destructive.test(cmd)) {
    out.style.borderColor = '#B91C1C';
    out.style.color = '#E5484D';
    out.innerHTML = '<strong>BLOCKED BY PRODUCTION SAFE MODE (Guarded):</strong> Destructive command intercepted in <code>tb-safemode</code> before transmission to remote PTY. Requires Touch ID / Face ID / Windows Hello / Polkit confirmation.';
  } else {
    out.style.borderColor = '#22C55E';
    out.style.color = '#22C55E';
    out.innerHTML = '<strong>ALLOWED (Read-Only):</strong> Command cleared <code>tb-safemode</code> with zero destructive pattern matches.';
  }
}

function renderBench(osKey, btn) {
  const tbody = document.getElementById('bench-tbody');
  if (!tbody) return;
  const rows = BENCH_DATA[osKey] || BENCH_DATA.macos;
  tbody.innerHTML = rows.map((r, idx) => `
    <tr style="${idx === 0 ? 'font-weight:700; color:var(--tb-text);' : ''}">
      <td>${idx === 0 ? '<span style="color:var(--tb-emerald);">●</span> ' : ''}${r[0]}</td>
      <td>${r[1]}</td>
      <td>${r[2]}</td>
      <td>${r[3]}</td>
      <td>${r[4]}</td>
      <td>${r[5]}</td>
      <td>${r[6]}</td>
      <td>${r[7]}</td>
    </tr>
  `).join('');
  if (btn && btn.parentElement) {
    btn.parentElement.querySelectorAll('.tab-pill').forEach(p => p.classList.remove('active'));
    btn.classList.add('active');
  }
}

function setPricingCurrency(cur) {
  const pro = document.getElementById('price-pro');
  const team = document.getElementById('price-team');
  const btnUsd = document.getElementById('cur-usd');
  const btnMvr = document.getElementById('cur-mvr');
  if (!pro || !team) return;
  if (cur === 'MVR') {
    pro.innerHTML = 'Rf 77 <span style="font-size:13px; color:var(--tb-muted);">/ month (Rf 740/yr)</span>';
    team.innerHTML = 'Rf 123 <span style="font-size:13px; color:var(--tb-muted);">/ seat / mo (Rf 1,200/yr)</span>';
    if (btnUsd) btnUsd.classList.remove('active');
    if (btnMvr) btnMvr.classList.add('active');
  } else {
    pro.innerHTML = '$5 <span style="font-size:13px; color:var(--tb-muted);">/ month ($48/yr)</span>';
    team.innerHTML = '$8 <span style="font-size:13px; color:var(--tb-muted);">/ seat / mo ($78/yr)</span>';
    if (btnUsd) btnUsd.classList.add('active');
    if (btnMvr) btnMvr.classList.remove('active');
  }
}

async function probePortalServer() {
  const originInput = document.getElementById('portal-origin');
  const statusEl = document.getElementById('portal-health');
  if (!originInput || !statusEl) return;
  const origin = originInput.value.trim().replace(/\/+$/, '');
  if (!origin.startsWith('https://')) {
    statusEl.style.color = '#E5484D';
    statusEl.textContent = 'Error: server origin must use https://';
    return;
  }
  statusEl.style.color = 'var(--tb-muted)';
  statusEl.textContent = 'Probing /healthz…';
  try {
    const res = await fetch(origin + '/healthz');
    if (!res.ok) throw new Error('HTTP ' + res.status);
    const data = await res.json();
    statusEl.style.color = 'var(--tb-emerald)';
    statusEl.textContent = `Connected: profile=${data.profile} version=${data.version}`;
  } catch (err) {
    statusEl.style.color = '#D97706';
    statusEl.textContent = `Origin unreachable (${err.message})`;
  }
}

function submitDonationPreview() {
  const cur = document.getElementById('don-currency')?.value || 'MVR';
  const amt = Number(document.getElementById('don-amount')?.value || 0);
  const type = document.getElementById('don-type')?.value || 'LINK';
  const out = document.getElementById('don-status');
  if (!out) return;
  if (amt < 1) {
    out.style.color = '#E5484D';
    out.textContent = 'Please enter a valid amount.';
    return;
  }
  out.style.color = 'var(--tb-emerald)';
  out.textContent = `Ready to POST /v2/donations (${cur} ${amt}, Swipe ${type}) to https://api.termbase.app once production API is live.`;
}

if (document.getElementById('bench-tbody')) {
  renderBench('macos');
}

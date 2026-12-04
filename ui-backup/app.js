(function () {
  const { SHAPES, COLORS, ghostSVG, shapeName, colorName } = window.GHOSTS;
  const $ = (s, r = document) => r.querySelector(s);
  const $$ = (s, r = document) => [...r.querySelectorAll(s)];
  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
  const icon = (n, cls = "") => `<svg class="i ${cls}" viewBox="0 0 24 24" aria-hidden="true">${window.ICONS[n]}</svg>`;
  const isMobile = () => matchMedia("(max-width: 760px)").matches;
  const clock = () => new Date().toLocaleTimeString("ru-RU", { hour: "2-digit", minute: "2-digit" });
  const GAP_MS = 20 * 60 * 1000;
  const MONTHS_RU = ["января","февраля","марта","апреля","мая","июня","июля","августа","сентября","октября","ноября","декабря"];
  const tsOf = (m) => (typeof m.at === "number" ? m.at : Date.parse(m.at));
  const dayStart = (t) => { const d = new Date(t); d.setHours(0, 0, 0, 0); return d.getTime(); };
  function formatSep(t, now = Date.now()) {
    const d = new Date(t);
    const time = d.toLocaleTimeString("ru-RU", { hour: "2-digit", minute: "2-digit" });
    const diff = Math.round((dayStart(now) - dayStart(t)) / 86400000);
    if (diff === 0) return `Сегодня, ${time}`;
    if (diff === 1) return `Вчера, ${time}`;
    return `${d.getDate()} ${MONTHS_RU[d.getMonth()]}`;
  }
  function needsSep(prevT, t) {
    if (prevT == null || !Number.isFinite(t)) return true;
    if (dayStart(prevT) !== dayStart(t)) return true;
    return t - prevT > GAP_MS;
  }
  function atLocal(daysAgo, h, min) {
    const d = new Date();
    d.setDate(d.getDate() - daysAgo);
    d.setHours(h, min, 0, 0);
    return d.getTime();
  }
  const sepHTML = (t) => `<div class="gh-sep">${esc(formatSep(t))}</div>`;

  const IDLE_TIP = "Свободен";
  const activityOf = (a) => {
    if (a.status === "working") return a.task || "Думает над ответом";
    if (a.status === "waiting") return a.task || "Ждёт вашего ответа";
    if (a.status === "error") return a.task || "Ошибка";
    return IDLE_TIP;
  };

  let uid = 10;
  const FIRST = () => [{
    id: "a1", name: "Призрак", shape: "classic", color: "#e6e6e6", status: "idle",
    prompt: "Твой первый призрак. Отвечает на вопросы, пишет тексты и код, помогает с файлами и делами на компьютере.",
    msgs: [{ r: "ai", t: "Привет! Я твой первый призрак. Расскажи, чем помочь — могу работать с файлами на твоём ПК и запускать задачи на общей виртуальной машине.", at: atLocal(0, 9, 41) }],
  }];
  const DEMO = () => [
    FIRST()[0],
    { id: "a2", name: "Кодер", shape: "wave", color: "#7ab5f5", status: "working",
      task: "Запускает cargo test на машине",
      prompt: "Пишет и правит код в проектах. Запускает сборку и тесты на виртуальной машине, коммитит только после подтверждения.",
      msgs: [
        { r: "me", t: "Прогони линтер в api", at: atLocal(2, 16, 42) },
        { r: "ai", t: "Готово — замечаний нет, можно двигаться дальше.", at: atLocal(2, 16, 43) },
        { r: "me", t: "Почини падающие тесты в crates/api", at: atLocal(1, 23, 10) },
        { r: "ai", t: "Смотрю. Нашёл два упавших теста — оба из-за изменённого формата ответа. Запускаю прогон на машине.", at: atLocal(1, 23, 11) },
        { r: "tool", t: "VM · cargo test --workspace" },
        { r: "tool", t: "ПК · чтение src/routes/billing.rs" },
      ], typing: true },
    { id: "a3", name: "Секретарь", shape: "plump", color: "#e69bb8", status: "waiting",
      task: "Ждёт вашего ответа",
      prompt: "Разбирает почту и календарь, готовит черновики писем. Перед отправкой всегда спрашивает.",
      msgs: [
        { r: "me", t: "Ответь Ивану про встречу в четверг", at: atLocal(0, 8, 55) },
        { r: "ai", t: "Черновик готов:\n«Иван, в четверг в 15:00 мне удобно. Пришлю ссылку на звонок заранее.»\n\nОтправить как есть или поправить?", at: atLocal(0, 8, 56) },
      ] },
    { id: "a4", name: "Исследователь", shape: "slim", color: "#69c6ae", status: "error",
      task: "Ошибка: виртуальная машина не отвечает",
      prompt: "Собирает сведения из сети, сравнивает источники и возвращается с короткой сводкой и ссылками.",
      msgs: [
        { r: "me", t: "Собери обзор по локальным моделям распознавания речи", at: atLocal(2, 19, 20) },
        { r: "tool", t: "VM · браузер недоступен" },
        { r: "ai", t: "Не удалось продолжить: виртуальная машина не отвечает. Запусти её в настройках призрака и повтори запрос.", at: atLocal(2, 19, 21) },
      ] },
  ];

  const q = new URLSearchParams(location.search);
  const state = {
    agents: q.has("fresh") ? FIRST() : DEMO(),
    demo: q.has("fresh") ? "fresh" : "demo",
    view: "home",
    cur: null,
    modal: null,
    compare: q.has("compare"),
    vm: { on: true },
  };
  const timers = {};
  const agent = (id) => state.agents.find((a) => a.id === id);

  $("#root").innerHTML = `
  <nav class="glass gh-rail" aria-label="Разделы">
    <div class="gh-mark" aria-hidden="true">${ghostSVG("classic", "#e6e6e6", { cls: "gsvg--still", noShadow: true })}</div>
    <button class="gh-ib on" id="railHome" aria-label="Главная" title="Главная">${icon("house")}</button>
    <button class="gh-ib" data-mock="Команды" aria-label="Команды" title="Команды">${icon("terminal")}</button>
    <span class="gh-grow"></span>
    <button class="gh-ib" data-mock="Профиль" aria-label="Профиль" title="Профиль">${icon("user-round")}</button>
    <button class="gh-ib" data-mock="Настройки" aria-label="Настройки" title="Настройки">${icon("settings-2")}</button>
  </nav>
  <div class="gh-wins">
    <button class="gh-win" aria-label="Свернуть">${icon("minus")}</button>
    <button class="gh-win" aria-label="Развернуть">${icon("square")}</button>
    <button class="gh-win gh-close" aria-label="Закрыть">${icon("x")}</button>
  </div>
  <main class="gh-main">
    <section class="view view--home" id="vHome"></section>
    <section class="view view--chat" id="vChat"></section>
  </main>
  <section class="view view--profile" id="vProfile" aria-label="Карточка призрака"></section>
  <div class="overlay" id="overlay"></div>
  <div class="glass--sm glass--dense toast" id="toast" role="status"></div>`;

  function toast(msg) {
    const t = $("#toast"); t.textContent = msg; t.classList.add("on");
    clearTimeout(timers.toast); timers.toast = setTimeout(() => t.classList.remove("on"), 2200);
  }

  /* ---------- tooltip (client asy-tooltip) ---------- */
  function tipHide() { $("#asyTip")?.remove(); }
  function tipShow(el, text) {
    tipHide();
    const tip = document.createElement("div");
    tip.className = "asy-tooltip asy-tooltip--top";
    tip.id = "asyTip";
    tip.innerHTML = `<div class="asy-tooltip__inner">${esc(text)}</div><div class="asy-tooltip__arrow"></div>`;
    document.body.appendChild(tip);
    const r = el.getBoundingClientRect();
    const t = tip.getBoundingClientRect();
    const gap = 12;
    const preferBottom = r.top > innerHeight * 0.4;
    let side = preferBottom ? "bottom" : "top";
    let top = preferBottom ? r.bottom + gap : r.top - gap - t.height;
    if (!preferBottom && top < 8) { side = "bottom"; top = r.bottom + gap; }
    if (preferBottom && top + t.height > innerHeight - 8) { side = "top"; top = r.top - gap - t.height; }
    tip.className = "asy-tooltip asy-tooltip--" + side;
    let left = r.left + r.width / 2 - t.width / 2;
    const minL = 12, maxL = innerWidth - t.width - 12;
    const shift = left < minL ? minL - left : left > maxL ? maxL - left : 0;
    left += shift;
    tip.style.top = `${top}px`;
    tip.style.left = `${left}px`;
    if (shift) {
      const arrow = tip.querySelector(".asy-tooltip__arrow");
      arrow.style.left = `calc(50% - ${shift}px)`;
    }
  }

  /* ---------- home ---------- */
  function cardHTML(a, i) {
    return `<button class="gcard" data-id="${a.id}" data-status="${a.status}" style="--i:${i};--gc:${a.color}" aria-label="${esc(a.name)}">
        <span class="gcard__orb">
          <span class="gcard__glow"></span>
          <span class="gcard__face"></span>
          <span class="gcard__sheen"></span>
          <span class="gcard__rim" aria-hidden="true"></span>
          <span class="gcard__ghost">${ghostSVG(a.shape, a.color)}</span>
          <span class="sdot" data-status="${a.status}" data-tip="${esc(activityOf(a))}" role="img" aria-label="${esc(activityOf(a))}"></span>
        </span>
        <span class="gcard__name">${esc(a.name)}</span>
      </button>`;
  }
  function addCardHTML(i) {
    return `<button class="gcard gcard--add" id="addGhost" style="--i:${i}" aria-label="Добавить призрака">
        <span class="gcard__orb"><span class="gcard__plus">${icon("plus")}</span></span>
      </button>`;
  }
  function renderHome() {
    if (state.compare) return renderCompare();
    const cards = state.agents.map((a, i) => cardHTML(a, i)).join("");
    $("#vHome").innerHTML = `
      <div class="home" data-cards="caption">
        <h1 class="home__title">${state.agents.length === 1 && state.demo === "fresh" ? "Знакомьтесь, ваш призрак" : "Ваши призраки"}</h1>
        <p class="home__sub">${state.agents.length === 1 && state.demo === "fresh" ? "Он уже готов к работе. Откройте чат или создайте других призраков под свои задачи." : "У каждого призрака свой характер, инструкции и один непрерывный чат. Машина у всех общая."}</p>
        <div class="cards">${cards}${addCardHTML(state.agents.length)}</div>
      </div>
      <div class="glass--sm demo-bar" role="group" aria-label="Демо-данные"><span>ДЕМО</span>
        <button data-demo="fresh" class="${state.demo === "fresh" ? "on" : ""}">Первый запуск</button>
        <button data-demo="demo" class="${state.demo === "demo" ? "on" : ""}">Все состояния</button></div>`;
    bindCardTips();
  }
  function renderCompare() {
    const rows = [
      ["caption", "Подпись снизу"],
      ["inset", "Имя внутри круга"],
      ["medallion", "Медальон, подпись снизу"],
    ];
    const agents = DEMO();
    $("#vHome").innerHTML = `<div class="compare">${rows.map(([id, label]) => `
      <section class="compare__row" data-cards="${id}">
        <h2 class="compare__label">${label}</h2>
        <div class="cards">${agents.map((a, i) => cardHTML(a, i)).join("")}${addCardHTML(agents.length)}</div>
      </section>`).join("")}</div>`;
    bindCardTips();
  }

  function bindCardTips() {
    $$("#vHome .sdot").forEach((dot) => {
      dot.addEventListener("mouseenter", () => tipShow(dot, dot.dataset.tip));
      dot.addEventListener("mouseleave", tipHide);
      dot.addEventListener("focus", () => tipShow(dot, dot.dataset.tip));
      dot.addEventListener("blur", tipHide);
    });
  }

  $("#vHome").addEventListener("click", (e) => {
    const d = e.target.closest("[data-demo]");
    if (d) { tipHide(); state.demo = d.dataset.demo; state.agents = d.dataset.demo === "fresh" ? FIRST() : DEMO(); renderHome(); return; }
    if (e.target.closest("#addGhost")) return openCreate();
    const dot = e.target.closest(".sdot");
    if (dot) {
      e.preventDefault(); e.stopPropagation();
      if (isMobile()) {
        const open = $("#asyTip");
        if (open) tipHide(); else tipShow(dot, dot.dataset.tip);
      }
      return;
    }
    const c = e.target.closest(".gcard[data-id]");
    if (c) { tipHide(); openChat(c.dataset.id); }
  });

  function refreshStatus(id) {
    const a = agent(id); if (!a) return;
    const tip = activityOf(a);
    const card = $(`.gcard[data-id="${id}"]`);
    if (card) {
      card.dataset.status = a.status;
      const dot = $(".sdot", card);
      if (dot) { dot.dataset.status = a.status; dot.dataset.tip = tip; dot.setAttribute("aria-label", tip); }
    }
  }

  /* ---------- chat ---------- */
  function msgHTML(a, m) {
    if (m.r === "tool") return `<div class="gh-tool">${icon(m.t.startsWith("ПК") ? "monitor" : "square-terminal")}<span>${esc(m.t)}</span></div>`;
    const ai = m.r === "ai";
    return `<div class="gh-bubble gh-bubble--${ai ? "assistant" : "user"}"><div class="gh-row">${ai ? `<span class="gh-av">${ghostSVG(a.shape, a.color, { cls: "gsvg--still", noShadow: true })}</span>` : ""}<div class="gh-bubble__text">${esc(m.t)}</div></div></div>`;
  }
  function transcriptHTML(a) {
    let html = "", prev = null;
    for (const m of a.msgs) {
      const t = tsOf(m);
      if (m.r !== "tool" && needsSep(prev, t)) html += sepHTML(t);
      if (m.r !== "tool" && Number.isFinite(t)) prev = t;
      html += msgHTML(a, m);
    }
    if (a.typing) html += typingHTML(a);
    return html;
  }
  function appendToTranscript(a, m, extra = "") {
    const tr = $("#tr"); if (!tr) return;
    if (m.r !== "tool") {
      const prev = [...a.msgs].reverse().find((x) => x !== m && x.r !== "tool");
      if (needsSep(prev ? tsOf(prev) : null, tsOf(m))) tr.insertAdjacentHTML("beforeend", sepHTML(tsOf(m)));
    }
    tr.insertAdjacentHTML("beforeend", msgHTML(a, m) + extra);
    tr.scrollTop = tr.scrollHeight;
  }
  const typingHTML = (a) => `<div class="gh-bubble gh-bubble--assistant" id="typing"><div class="gh-row"><span class="gh-av">${ghostSVG(a.shape, a.color, { cls: "gsvg--still", noShadow: true })}</span><div class="gh-bubble__text typing"><i></i><i></i><i></i></div></div></div>`;

  function renderChat() {
    const a = agent(state.cur); if (!a) return;
    $("#vChat").innerHTML = `
      <div class="chatbar">
        <button class="glass--sm tb-back" id="tbBack" aria-label="Назад к агентам">${icon("chevron-left")}</button>
        <button class="glass--sm gbubble" id="tbBubble" type="button" aria-label="Открыть карточку ${esc(a.name)}">
          <span class="gbubble__ico" id="tbGhost">${ghostSVG(a.shape, a.color, { cls: "gsvg--still", noShadow: true })}</span>
          <span class="gbubble__name" id="tbName">${esc(a.name)}</span>
        </button>
      </div>
      <div class="gh-transcript-shell"><div class="gh-transcript" id="tr">${transcriptHTML(a)}</div></div>
      <div class="scrim"></div>
      <form class="glass gh-composer" id="composer" autocomplete="off">
        <textarea class="gh-composer__ph" id="inp" rows="1" placeholder="Напишите ${esc(a.name)}…" aria-label="Сообщение"></textarea>
        <div class="gh-composer__bar">
          <button type="button" class="gh-pill mono" data-mock="Выбор модели">Asyris · авто</button>
          <button type="button" class="gh-pill gh-pill--pc" data-mock="Разрешения ПК (макет)">${icon("monitor")}<span>ПК · по разрешениям</span></button>
          <span class="gh-grow"></span>
          <button type="submit" class="gh-voice" id="send" aria-label="Отправить" disabled>${icon("arrow-up")}</button>
        </div>
      </form>`;
    const tr = $("#tr"); tr.scrollTop = tr.scrollHeight;
    const inp = $("#inp"), send = $("#send");
    inp.addEventListener("input", () => { send.disabled = !inp.value.trim(); inp.style.height = "auto"; inp.style.height = Math.min(inp.scrollHeight, 140) + "px"; });
    inp.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); $("#composer").requestSubmit(); } });
    $("#composer").addEventListener("submit", (e) => { e.preventDefault(); const t = inp.value.trim(); if (t) { inp.value = ""; inp.style.height = "auto"; send.disabled = true; sendMsg(a.id, t); } });
    if (!isMobile()) setTimeout(() => inp.focus(), 50);
    $("#tbBack").onclick = goHome;
    $("#tbBubble").onclick = () => openProfile(a.id);
  }

  function syncChatChrome(a) {
    const g = $("#tbGhost"); if (g) g.innerHTML = ghostSVG(a.shape, a.color, { cls: "gsvg--still", noShadow: true });
    const n = $("#tbName"); if (n) n.textContent = a.name;
    const b = $("#tbBubble"); if (b) b.setAttribute("aria-label", `Открыть карточку ${a.name}`);
    const ph = $("#inp"); if (ph) ph.placeholder = `Напишите ${a.name}…`;
    $$(".gh-av").forEach((el) => (el.innerHTML = ghostSVG(a.shape, a.color, { cls: "gsvg--still", noShadow: true })));
  }

  function openChat(id) {
    state.cur = id; state.view = "chat"; $("#app").dataset.view = "chat";
    renderChat();
    if (agent(id).typing) startTypingFinish(id);
  }
  function goHome() {
    closeModal(); closeProfile();
    state.view = "home"; state.cur = null; $("#app").dataset.view = "home"; renderHome();
  }
  $("#railHome").onclick = () => { if (state.view !== "home") goHome(); };

  const REPLIES = [
    (a, t) => `Принял: «${t.length > 60 ? t.slice(0, 57) + "…" : t}». Берусь за это.\nСначала прикину план, потом сделаю и отчитаюсь. Если понадобится доступ к файлам на ПК — спрошу.`,
    (a, t) => `Готово, разобрался. Результат собрал в рабочей папке на общей машине. Хочешь, покажу, что именно изменилось?`,
    (a, t) => `Понял. ${a.prompt.split(".")[0]} — это как раз по моей части. Уточни только: нужен быстрый ответ или подробный разбор?`,
  ];
  function sendMsg(id, text) {
    const a = agent(id);
    a.msgs.push({ r: "me", t: text, at: Date.now() });
    a.status = "working"; a.typing = true; a.task = "Думает над ответом";
    appendToTranscript(a, a.msgs[a.msgs.length - 1], typingHTML(a));
    refreshStatus(id); startTypingFinish(id, 1800 + Math.random() * 900);
    a.rep = (a.rep || 0) + 1;
  }
  function startTypingFinish(id, ms) {
    clearTimeout(timers["rep" + id]);
    timers["rep" + id] = setTimeout(() => {
      const a = agent(id); if (!a) return;
      const text = REPLIES[((a.rep || 1) - 1) % REPLIES.length](a, [...a.msgs].reverse().find((m) => m.r === "me")?.t || "");
      a.typing = false;
      a.msgs.push({ r: "ai", t: text, at: clock() });
      a.status = a.rep % 3 === 0 ? "waiting" : "idle";
      a.task = a.status === "waiting" ? "Ждёт вашего ответа" : "";
      if (state.cur === id && (state.view === "chat" || state.view === "profile")) {
        const ty = $("#typing"); if (ty) ty.remove();
        const tr = $("#tr"); if (tr) { tr.insertAdjacentHTML("beforeend", msgHTML(a, a.msgs[a.msgs.length - 1])); tr.scrollTop = tr.scrollHeight; }
      }
      refreshStatus(id);
      if (state.modal === "profile" || state.view === "profile") refreshOpenProfile(a);
    }, ms || 3400);
  }

  /* ---------- computer screen ---------- */
  function pcHTML(a) {
    const down = a.status === "error" || !state.vm.on;
    const st = down ? "Нет связи" : "Работает";
    let body;
    if (down) {
      body = `<div class="pc__off">Нет связи с машиной<br><span>host asyris-vm: connection refused</span></div>`;
    } else if (a.status === "working") {
      body = `<pre class="pc__term"><span class="dim">asyris@vm:~/api$</span> cargo test --workspace
   Compiling api <span class="dim">v0.1.0</span>
    Finished test <span class="dim">[unoptimized]</span>
     Running tests/shop.rs
test payments::webhook_amount <span class="ok">ok</span>
test payments::stars_dedup <span class="ok">ok</span>
test tribute::no_email <span class="ok">ok</span>
<span class="dim">running 21 tests…</span>
<span class="pc__cursor"></span></pre>`;
    } else if (a.status === "waiting") {
      body = `<pre class="pc__term"><span class="dim">asyris@vm:~$</span> cat ~/drafts/ivan.txt
Иван, в четверг в 15:00 мне удобно.
Пришлю ссылку на звонок заранее.

<span class="dim">asyris@vm:~$</span> <span class="pc__cursor"></span></pre>`;
    } else {
      body = `<pre class="pc__term"><span class="dim">asyris@vm:~$</span> uname -a
Linux asyris-vm 6.8.0 x86_64 GNU/Linux
<span class="dim">asyris@vm:~$</span> <span class="pc__cursor"></span></pre>`;
    }
    return `<div class="pc" data-on="${down ? 0 : 1}">
      <div class="pc__bar"><span class="pc__dots"><i></i><i></i><i></i></span><b>Asyris VM</b><span class="pc__pill"><i></i>${st}</span></div>
      <div class="pc__desktop"><div class="pc__win"><div class="pc__winbar">terminal — ~/</div>${body}</div></div>
    </div>`;
  }

  function swatchesHTML(sel) {
    return COLORS.map((c) => `<button type="button" data-color="${c.v}" class="${c.v === sel ? "selected" : ""}" style="background:${c.v}" title="${c.n}" aria-label="${c.n}" aria-pressed="${c.v === sel}">${c.v === sel ? icon("check") : ""}</button>`).join("");
  }
  function shapesHTML(sel, color) {
    return SHAPES.map((s) => `<button type="button" data-shape="${s.id}" class="shape ${s.id === sel ? "selected" : ""}" title="${s.name}" aria-label="${s.name}" aria-pressed="${s.id === sel}">${ghostSVG(s.id, color, { cls: "gsvg--still", noShadow: true })}</button>`).join("");
  }

  /* ---------- profile: desktop modal / mobile full screen ---------- */
  function openProfile(id) {
    const a = agent(id); if (!a) return;
    if (isMobile()) {
      closeModal();
      state.view = "profile";
      $("#app").dataset.view = "profile";
      renderMobileProfile(a);
    } else {
      state.modal = "profile";
      renderDesktopProfile(a);
    }
  }
  function closeProfile() {
    if (state.view === "profile") {
      state.view = "chat";
      $("#app").dataset.view = "chat";
      $("#vProfile").innerHTML = "";
    }
  }
  function refreshOpenProfile(a) {
    if (state.view === "profile") renderMobileProfile(a, { keepScroll: true, acc: $("#vProfile")?.dataset.acc });
    else if (state.modal === "profile") {
      const screen = $("#pcBox"); if (screen) screen.innerHTML = pcHTML(a);
    }
  }

  function bindProfileEditors(root, a) {
    const nameEl = $("[data-name]", root);
    if (nameEl) {
      nameEl.addEventListener("input", () => {
        a.name = nameEl.value.trim() || "Призрак";
        syncChatChrome(a);
      });
      nameEl.addEventListener("blur", () => { if (!nameEl.value.trim()) nameEl.value = a.name; });
    }
    root.addEventListener("click", (e) => {
      const sh = e.target.closest("[data-shape]");
      if (sh) { a.shape = sh.dataset.shape; paintProfile(root, a); syncChatChrome(a); return; }
      const col = e.target.closest("[data-color]");
      if (col) { a.color = col.dataset.color; paintProfile(root, a); syncChatChrome(a); return; }
    });
    const prompt = $("[data-prompt]", root);
    if (prompt) prompt.addEventListener("input", () => { a.prompt = prompt.value; });
  }

  function paintProfile(root, a) {
    const g = $("[data-ava]", root); if (g) g.innerHTML = ghostSVG(a.shape, a.color);
    const sh = $("[data-shapes]", root); if (sh) sh.innerHTML = shapesHTML(a.shape, a.color);
    const ico = $("[data-shape-ico]", root); if (ico) ico.innerHTML = ghostSVG(a.shape, a.color, { cls: "gsvg--still", noShadow: true });
    const sw = $("[data-color-ico]", root); if (sw) sw.style.setProperty("--swatch", a.color);
    const co = $("[data-colors]", root); if (co) co.innerHTML = swatchesHTML(a.color);
    $$("[data-shape-val]", root).forEach((el) => { el.textContent = shapeName(a.shape); });
    $$("[data-color-val]", root).forEach((el) => { el.textContent = colorName(a.color); });
    const pc = $("[data-pc]", root); if (pc) pc.innerHTML = pcHTML(a);
    const csv = $("[data-comp-val]", root);
    if (csv) csv.textContent = a.status === "error" || !state.vm.on ? "Нет связи" : "Работает";
  }

  function renderDesktopProfile(a) {
    const o = $("#overlay"); o.classList.add("open");
    o.innerHTML = `<div class="wb-dialog wb-dialog--wide wb-dialog--profile" role="dialog" aria-modal="true" aria-labelledby="pName">
      <button type="button" class="dclose dclose-abs" data-close aria-label="Закрыть">${icon("x")}</button>
      <div class="wb-dialog-body" id="pBody" style="padding-top:28px">
        <div class="prof-hero">
          <div class="prof-hero__ghost" data-ava>${ghostSVG(a.shape, a.color)}</div>
          <input class="prof-hero__name" id="pName" data-name maxlength="24" value="${esc(a.name)}" aria-label="Имя">
        </div>
        <div class="grp"><span class="lbl">Форма</span><div class="shapes" data-shapes>${shapesHTML(a.shape, a.color)}</div></div>
        <div class="grp"><span class="lbl">Цвет</span><div class="swatches" data-colors>${swatchesHTML(a.color)}</div></div>
        <label class="grp field" style="display:block"><span class="lbl">Инструкции</span><textarea class="fld" data-prompt rows="4">${esc(a.prompt)}</textarea></label>
        <div class="grp"><span class="lbl">Компьютер</span><div data-pc id="pcBox">${pcHTML(a)}</div></div>
      </div>
      <footer><button type="button" class="btn btn--danger" id="pDel"><span>Удалить призрака</span></button></footer>
    </div>`;
    bindProfileEditors(o, a);
    wireDelete($("#pDel"), a);
  }

  function renderMobileProfile(a, opts = {}) {
    const acc = opts.acc || "";
    const scroll = opts.keepScroll ? $("#vProfile .prof-scroll")?.scrollTop : 0;
    const editing = opts.editing || false;
    $("#vProfile").dataset.acc = acc;
    $("#vProfile").innerHTML = `
      <div class="prof-top"><button class="m-glass-btn" id="profBack" aria-label="Назад к чату">${icon("arrow-left")}</button></div>
      <div class="prof-scroll">
        <div class="prof-hero prof-hero--m">
          <div class="prof-hero__ghost" data-ava>${ghostSVG(a.shape, a.color)}</div>
          <input class="prof-name" data-name maxlength="24" value="${esc(a.name)}" aria-label="Имя" ${editing ? "" : "readonly"}>
          <button type="button" class="prof-edit" id="profEdit">${icon("pencil")}<span>${editing ? "Готово" : "Изменить"}</span></button>
        </div>
        <div class="m-group"><div class="m-group__body glass">
          <button type="button" class="m-row m-row--button ${acc === "shape" ? "is-open" : ""}" data-acc="shape">
            <span class="m-row__icon m-row__icon--ghost" data-shape-ico>${ghostSVG(a.shape, a.color, { cls: "gsvg--still", noShadow: true })}</span>
            <span class="m-row__label">Форма</span>
            <span class="m-row__value" data-shape-val>${esc(shapeName(a.shape))}</span>
            <span class="m-row__chevron">${icon("chevron-right")}</span>
          </button>
          <div class="acc ${acc === "shape" ? "is-open" : ""}" data-acc-panel="shape"><div class="shapes" data-shapes>${shapesHTML(a.shape, a.color)}</div></div>
          <button type="button" class="m-row m-row--button ${acc === "color" ? "is-open" : ""}" data-acc="color">
            <span class="m-row__icon m-row__icon--swatch" data-color-ico style="--swatch:${a.color}"></span>
            <span class="m-row__label">Цвет</span>
            <span class="m-row__value" data-color-val>${esc(colorName(a.color))}</span>
            <span class="m-row__chevron">${icon("chevron-right")}</span>
          </button>
          <div class="acc ${acc === "color" ? "is-open" : ""}" data-acc-panel="color"><div class="swatches" data-colors>${swatchesHTML(a.color)}</div></div>
          <button type="button" class="m-row m-row--button ${acc === "prompt" ? "is-open" : ""}" data-acc="prompt">
            <span class="m-row__icon">${icon("file-text")}</span>
            <span class="m-row__label">Инструкции</span>
            <span class="m-row__value">${esc(a.prompt.split(".")[0] || "—")}</span>
            <span class="m-row__chevron">${icon("chevron-right")}</span>
          </button>
          <div class="acc ${acc === "prompt" ? "is-open" : ""}" data-acc-panel="prompt"><textarea class="fld" data-prompt rows="5">${esc(a.prompt)}</textarea></div>
          <button type="button" class="m-row m-row--button" data-acc="comp">
            <span class="m-row__icon">${icon("monitor")}</span>
            <span class="m-row__label">Компьютер</span>
            <span class="m-row__value" data-comp-val>${a.status === "error" || !state.vm.on ? "Нет связи" : "Работает"}</span>
            <span class="m-row__chevron">${icon("chevron-right")}</span>
          </button>
        </div></div>
        <div class="m-group">
          <div class="m-group__header">Компьютер</div>
          <div class="m-group__body glass" data-pc>${pcHTML(a)}</div>
        </div>
        <div class="prof-footer"><button type="button" class="btn btn--danger" id="pDel"><span>Удалить призрака</span></button></div>
      </div>`;
    bindProfileEditors($("#vProfile"), a);
    $("#profBack").onclick = () => { closeProfile(); };
    const edit = $("#profEdit");
    const name = $("[data-name]", $("#vProfile"));
    edit.onclick = () => {
      const on = name.hasAttribute("readonly");
      if (on) { name.removeAttribute("readonly"); name.focus(); name.select(); edit.querySelector("span").textContent = "Готово"; }
      else { name.setAttribute("readonly", ""); edit.querySelector("span").textContent = "Изменить"; }
    };
    $$("#vProfile [data-acc]").forEach((btn) => {
      btn.addEventListener("click", () => {
        if (btn.dataset.acc === "comp") {
          $("[data-pc]", $("#vProfile"))?.scrollIntoView({ behavior: "smooth", block: "center" });
          return;
        }
        const id = btn.dataset.acc;
        const panel = $(`[data-acc-panel="${id}"]`);
        const open = !panel.classList.contains("is-open");
        $$("#vProfile .acc").forEach((p) => p.classList.remove("is-open"));
        $$("#vProfile .m-row.is-open").forEach((r) => r.classList.remove("is-open"));
        if (open) { panel.classList.add("is-open"); btn.classList.add("is-open"); $("#vProfile").dataset.acc = id; }
        else $("#vProfile").dataset.acc = "";
      });
    });
    wireDelete($("#pDel"), a);
    if (scroll) $("#vProfile .prof-scroll").scrollTop = scroll;
  }

  function wireDelete(btn, a) {
    if (!btn) return;
    btn.onclick = () => {
      if (!btn.classList.contains("is-armed")) {
        btn.classList.add("is-armed");
        const span = btn.querySelector("span");
        const prev = span ? span.textContent : btn.textContent;
        if (span) span.textContent = "Нажмите ещё раз — удалить";
        else btn.textContent = "Нажмите ещё раз — удалить";
        clearTimeout(timers.del);
        timers.del = setTimeout(() => {
          btn.classList.remove("is-armed");
          if (span) span.textContent = prev;
          else btn.textContent = prev;
        }, 3000);
        return;
      }
      const name = a.name;
      state.agents = state.agents.filter((x) => x.id !== a.id);
      closeModal(); closeProfile(); goHome(); toast(`«${name}» удалён`);
    };
  }

  /* ---------- create modal (desktop dialog / mobile bottom sheet) ---------- */
  const draft = { name: "", shape: "classic", color: "#e6e6e6", prompt: "" };
  function openCreate() {
    Object.assign(draft, {
      name: "",
      shape: SHAPES[state.agents.length % SHAPES.length].id,
      color: COLORS[(state.agents.length + 1) % COLORS.length].v,
      prompt: "",
    });
    state.modal = "create";
    const o = $("#overlay"); o.classList.add("open");
    o.innerHTML = `<form class="wb-dialog" id="cform" role="dialog" aria-modal="true" aria-labelledby="cTitle" autocomplete="off">
      <div class="sheet-grab" aria-hidden="true"><span class="sheet-handle"></span></div>
      <header><div><h2 id="cTitle">Новый призрак</h2><p>Выберите облик и расскажите, что он должен делать. Чат с ним откроется сразу.</p></div><button type="button" class="dclose" data-close aria-label="Закрыть">${icon("x")}</button></header>
      <div class="wb-dialog-body">
        <div class="glass--sm preview"><span class="preview__ghost" id="cPrev"></span><div style="min-width:0"><div class="preview__name" id="cPrevName"></div><div class="preview__sub">Один призрак — один чат</div></div></div>
        <div class="grp"><span class="lbl">Форма</span><div class="shapes" id="cShapes"></div></div>
        <div class="grp"><span class="lbl">Цвет</span><div class="swatches" id="cColors"></div></div>
        <label class="grp field" style="display:block"><span class="lbl">Имя</span><input class="fld" id="cName" maxlength="24" placeholder="Например, Кодер" aria-required="true"></label>
        <label class="grp field" style="display:block"><span class="lbl">Инструкции</span><textarea class="fld" id="cPrompt" rows="4" placeholder="Что делает этот призрак, как общается и чего делать не должен…"></textarea></label>
      </div>
      <footer><button type="button" class="btn" data-close>Отмена</button><button type="submit" class="btn btn--primary" id="cOk" disabled>Создать</button></footer></form>`;
    paintCreate();
    if (!isMobile()) $("#cName").focus();
    $("#cShapes").onclick = (e) => { const b = e.target.closest("[data-shape]"); if (b) { draft.shape = b.dataset.shape; paintCreate(); } };
    $("#cColors").onclick = (e) => { const b = e.target.closest("[data-color]"); if (b) { draft.color = b.dataset.color; paintCreate(); } };
    $("#cName").oninput = (e) => { draft.name = e.target.value; paintCreate(true); };
    $("#cPrompt").oninput = (e) => { draft.prompt = e.target.value; };
    $("#cform").onsubmit = (e) => {
      e.preventDefault(); const name = draft.name.trim(); if (!name) return $("#cName").focus();
      const ag = { id: "a" + ++uid, name, shape: draft.shape, color: draft.color, prompt: draft.prompt.trim() || "Универсальный помощник. Инструкций пока нет — их можно задать в карточке призрака.", status: "idle", msgs: [] };
      ag.msgs.push({ r: "ai", t: `Привет! Я ${name}. ${draft.prompt.trim() ? "Запомнил свои инструкции и готов начинать." : "Инструкций у меня пока нет — расскажи, чем займёмся."}`, at: Date.now() - 40 * 60 * 1000 });
      state.agents.push(ag); closeModal(); openChat(ag.id);
    };
    if (isMobile()) enableSheetSwipe($("#cform"));
  }
  function paintCreate(onlyName) {
    $("#cPrev").innerHTML = ghostSVG(draft.shape, draft.color);
    $("#cPrevName").textContent = draft.name.trim() || "Без имени";
    $("#cOk").disabled = !draft.name.trim();
    if (onlyName) return;
    $("#cShapes").innerHTML = shapesHTML(draft.shape, draft.color);
    $("#cColors").innerHTML = swatchesHTML(draft.color);
  }

  function enableSheetSwipe(dialog) {
    if (!dialog) return;
    const handle = dialog.querySelector(".sheet-grab") || dialog.querySelector(".sheet-handle") || dialog;
    let startY = 0, dy = 0, dragging = false;
    const onStart = (e) => {
      const y = e.touches ? e.touches[0].clientY : e.clientY;
      const top = dialog.getBoundingClientRect().top;
      if (y - top > 48 && e.target.closest(".wb-dialog-body, footer, input, textarea, button, .shape, .swatches")) return;
      startY = y; dy = 0; dragging = true; dialog.style.transition = "none";
    };
    const onMove = (e) => {
      if (!dragging) return;
      const y = e.touches ? e.touches[0].clientY : e.clientY;
      dy = Math.max(0, y - startY);
      dialog.style.transform = `translateY(${dy}px)`;
      if (e.cancelable) e.preventDefault();
    };
    const onEnd = () => {
      if (!dragging) return; dragging = false;
      dialog.style.transition = "transform .28s var(--m-spring)";
      if (dy > 96) closeModal();
      else dialog.style.transform = "";
    };
    handle.addEventListener("touchstart", onStart, { passive: true });
    dialog.addEventListener("touchstart", onStart, { passive: true });
    window.addEventListener("touchmove", onMove, { passive: false });
    window.addEventListener("touchend", onEnd);
    timers.swipeOff = () => {
      window.removeEventListener("touchmove", onMove);
      window.removeEventListener("touchend", onEnd);
    };
  }

  function closeModal() {
    if (typeof timers.swipeOff === "function") { timers.swipeOff(); timers.swipeOff = null; }
    state.modal = null;
    const o = $("#overlay"); o.classList.remove("open"); o.innerHTML = "";
  }
  $("#overlay").addEventListener("mousedown", (e) => {
    if (e.target.id === "overlay" || e.target.closest("[data-close]")) closeModal();
  });

  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    tipHide();
    if (state.modal) closeModal();
    else if (state.view === "profile") closeProfile();
  });
  document.addEventListener("click", (e) => {
    const m = e.target.closest("[data-mock]");
    if (m) toast(m.dataset.mock.includes("макет") ? m.dataset.mock : `${m.dataset.mock} — в макете не реализовано`);
  });

  /* ---------- boot ---------- */
  renderHome();
  if (q.get("open")) openChat(q.get("open"));
  if (q.has("create")) openCreate();
  if (q.has("profile") && state.cur) openProfile(state.cur);
  if (q.get("tip")) {
    requestAnimationFrame(() => {
      const dot = $(`.gcard[data-id="${q.get("tip")}"] .sdot`);
      if (dot) tipShow(dot, dot.dataset.tip);
    });
  }
  window.__asy = { state, openChat, openCreate, openProfile, goHome, sendMsg, tipShow, tipHide };
})();

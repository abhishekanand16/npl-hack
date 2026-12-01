const $ = selector => document.querySelector(selector);
const chooseFile = $("#choose-file");
const fileInput = $("#file-input");
const dropZone = $("#drop-zone");
const fileName = $("#file-name");
const fileDetails = $("#file-details");
const uploadStatus = $("#upload-status");
const aiStatus = $("#ai-status");
const languageButtons = [...document.querySelectorAll("[data-language]")];
const workspace = $("#workspace");
const tabs = [...document.querySelectorAll("[data-view]")];
const mobile = matchMedia("(max-width: 760px)");

const briefStatus = $("#brief-status");
const briefTimer = $("#brief-timer");
const briefResults = $("#brief-results");
const briefVerdict = $("#brief-verdict");
const generateBrief = $("#generate-brief");
const printBrief = $("#print-brief");
const ledgerList = $("#ledger-list");
const ledgerMessage = $("#ledger-message");
const ledgerFilter = $("#ledger-filter");
const pageFilter = $("#page-filter");
const kindFilters = $("#kind-filters");
const auditFilters = $("#audit-filters");
const ledgerViews = [...document.querySelectorAll("[data-ledger-view]")];
const suggestButton = $("#suggest-button");
const suggestStatus = $("#suggest-status");
const rejectedSuggestions = $("#rejected-suggestions");

const questionForm = $("#question-form");
const questionInput = $("#question-input");
const askButton = $("#ask-button");
const questionStatus = $("#question-status");
const questionResults = $("#question-results");
const checkForm = $("#check-form");
const checkInput = $("#check-input");
const checkButton = $("#check-button");
const checkStatus = $("#check-status");
const checkResults = $("#check-results");

const sourcePanel = $("#source-panel");
const sourceEmpty = $("#source-empty");
const sourceStatus = $("#source-status");
const sourceScroll = $("#source-scroll");
const sourceBody = $("#source-body");
const previousPage = $("#previous-page");
const nextPage = $("#next-page");
const openPdf = $("#open-pdf");

const fileLimit = 20 * 1024 * 1024;
const fileHint = "PDF or UTF-8 text · up to 20 MB";
const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { ignoreBOM: true });
const numbers = new Intl.NumberFormat();
const sectionKeys = ["facts", "issues", "arguments", "decision", "reasoning"];
const kindLabels = {
  reporter: "Reporter", neutral: "Neutral citation", manu: "MANU identifier",
  party: "Case name", statute: "Statute", act: "Act", article: "Constitution",
  court_rule: "Court rule", case_number: "Case number", other: "Other citation",
};
const caseKinds = new Set(["reporter", "neutral", "manu", "party", "case_number"]);
const statuteKinds = new Set(["statute", "act", "article"]);
const citationStatuses = { verified: "Verified", review: "Needs review", invented: "Absent from source" };
const labels = {
  en: {
    facts: "Facts", issues: "Issues", arguments: "Arguments", decision: "Decision", reasoning: "Reasoning",
    petitioner: "Petitioner / appellant", respondent: "Respondent", empty: "No points in the brief.",
    source: "Source", weak: "Weak match", invented: "Absent from source",
    review: "Needs review", closest: "Closest in judgment",
  },
  hi: {
    facts: "तथ्य", issues: "विचारणीय प्रश्न", arguments: "दलीलें", decision: "निर्णय", reasoning: "न्यायालय का तर्क",
    petitioner: "याचिकाकर्ता / अपीलकर्ता", respondent: "प्रतिवादी", empty: "सारांश में कोई बिंदु नहीं है।",
    source: "स्रोत", weak: "कमज़ोर मिलान", invented: "स्रोत में नहीं मिला",
    review: "जाँच आवश्यक", closest: "निर्णय में निकटतम",
  },
};

const state = {
  aiAvailable: false,
  judgment: null,
  pdfUrl: null,
  language: "en",
  ledger: [],
  ledgerView: "source",
  kind: "all",
  auditFilter: "all",
  briefs: new Map(),
  visibleBrief: null,
  auditRows: [],
  pages: new Map(),
  openPage: null,
  sourceOpener: null,
  upload: null,
  summary: null,
  timer: null,
  source: null,
  question: null,
  check: null,
  suggest: null,
};

function node(tag, className, text) {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text !== undefined) element.textContent = text;
  return element;
}

// A mahogany gavel striking its sound block, shown while work is in progress: an upright
// barrel head with a brass band and wider striking faces, a turned handle out of its side,
// and a two-tier block. Decorative only: the status text carries the meaning.
const GAVEL_SVG = `<svg viewBox="0 0 32 26" focusable="false">
  <g class="gavel-block">
    <rect class="wood-dark" x="1" y="22" width="16.2" height="3.2" rx=".7"/>
    <rect class="wood" x="2.8" y="19.7" width="12.6" height="2.6" rx=".6"/>
    <rect class="shine" x="3.4" y="20" width="11.4" height=".5" rx=".25"/>
  </g>
  <g class="gavel-hammer">
    <path class="wood" d="M15.6 12.5 L27.6 13.05 Q28.8 12.95 29.6 13.4 Q30.4 13.75 29.6 14.1 Q28.8 14.55 27.6 14.45 L15.6 15 Z"/>
    <rect class="shine" x="16.2" y="12.85" width="11" height=".4" rx=".2"/>
    <rect class="wood-dark" x="12.3" y="12.15" width="1.9" height="3.2" rx=".75"/>
    <rect class="wood" x="14" y="12.7" width="1.1" height="2.1" rx=".45"/>
    <rect class="wood-dark" x="14.9" y="12.35" width="1.2" height="2.8" rx=".55"/>
    <rect class="wood" x="5.6" y="9" width="7" height="9.6" rx="1.1"/>
    <rect class="wood-dark" x="5" y="7.9" width="8.2" height="1.9" rx=".9"/>
    <rect class="wood-dark" x="5" y="17.8" width="8.2" height="1.9" rx=".9"/>
    <rect class="groove" x="5.6" y="10.6" width="7" height=".45"/>
    <rect class="groove" x="5.6" y="16.6" width="7" height=".45"/>
    <rect class="brass" x="5.5" y="12.2" width="7.2" height="3.1"/>
    <rect class="brass-shine" x="5.5" y="12.5" width="7.2" height=".65"/>
    <rect class="shine" x="6.6" y="9.2" width="1.1" height="9.2" rx=".55"/>
  </g>
  <g class="gavel-sparks">
    <circle class="spark spark-1" cx="4.6" cy="19.3" r="1"/>
    <circle class="spark spark-2" cx="5.5" cy="18.7" r=".8"/>
    <circle class="spark spark-3" cx="13.6" cy="19.3" r="1"/>
    <circle class="spark spark-4" cx="12.7" cy="18.7" r=".8"/>
  </g>
</svg>`;

function setStatus(element, message, status = "") {
  element.textContent = message;
  element.dataset.state = status;
  if (status === "busy" || status === "thinking") {
    const gavel = document.createElement("span");
    gavel.className = "gavel";
    gavel.setAttribute("aria-hidden", "true");
    gavel.innerHTML = GAVEL_SVG;
    element.prepend(gavel);
  }
}

async function api(path, options, format = "json") {
  const response = await fetch(path, options);
  if (!response.ok) {
    const body = await response.json().catch(() => null);
    const fallback = response.status === 413 ? "The maximum file size is 20 MB." : "The request could not be completed. Try again.";
    throw new Error(body?.error || fallback);
  }
  if (response.status === 204) return null;
  if (format === "text") return response.text();
  const body = await response.json().catch(() => null);
  if (!body) throw new Error("The server returned a response NyayaBrief could not read.");
  return body;
}

function judgmentPath(action) {
  return `/api/judgments/${state.judgment.id}/${action}`;
}

function postJson(value, signal) {
  return { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(value), signal };
}

async function loadAiAvailability() {
  try {
    const models = await api("/api/models", { cache: "no-store" });
    state.aiAvailable = Boolean(models.openai);
    setStatus(aiStatus, state.aiAvailable ? "" : "Add OPENAI_API_KEY in .env and restart to enable AI features.");
  } catch {
    setStatus(aiStatus, "AI availability could not be checked. Refresh to try again.", "error");
  }
  if (state.judgment) {
    renderLedger();
    if (!state.question && questionResults.hidden) {
      setStatus(questionStatus, state.aiAvailable ? "" : "Paste an exact citation to find its source.");
    }
    void loadBrief();
  }
}

function kanoonLink(text, url, className = "source-link", citation = text) {
  if (!url?.startsWith("https://indiankanoon.org/search/?formInput=")) return document.createTextNode(text);
  const link = node("a", className, text);
  link.href = url;
  link.target = "_blank";
  link.rel = "noopener noreferrer";
  link.setAttribute("aria-label", `Search Indian Kanoon for ${citation} (opens in a new tab)`);
  return link;
}

function sourceLink(text, page, range) {
  if (!page) return document.createTextNode(text);
  const button = node("button", "source-link", text);
  button.type = "button";
  button.addEventListener("click", () => void openPage(page, range, button));
  return button;
}

function occurrenceFor(span) {
  return span.source ?? state.ledger.find(citation => citation.id === span.source_id)?.occurrences[0];
}

function citedText(text, span) {
  const source = occurrenceFor(span);
  return source ? sourceLink(text, source.page, source) : kanoonLink(text, span.kanoon_url);
}

function showSource() {
  if (mobile.matches) sourcePanel.showModal();
  else sourcePanel.show();
}

function renderSource(text, range) {
  const bytes = encoder.encode(text);
  const start = range?.byte_start;
  const end = range?.byte_end;
  sourceScroll.scrollTop = 0;
  if (!Number.isInteger(start) || !Number.isInteger(end) || start < 0 || end <= start || end > bytes.length) {
    sourceBody.textContent = text;
    return;
  }
  const highlight = node("mark", "source-highlight", decoder.decode(bytes.subarray(start, end)));
  sourceBody.replaceChildren(
    decoder.decode(bytes.subarray(0, start)),
    highlight,
    decoder.decode(bytes.subarray(end)),
  );
  sourceScroll.scrollTop += highlight.getBoundingClientRect().top - sourceScroll.getBoundingClientRect().top - 24;
}

async function openPage(page, range, opener) {
  if (!state.judgment || page < 1 || page > state.judgment.page_count) return;
  if (opener) state.sourceOpener = opener;
  state.source?.abort();
  state.source = null;
  state.openPage = page;
  sourceEmpty.hidden = true;
  if (!sourcePanel.open) showSource();
  $("#source-page").textContent = `Page ${page} of ${state.judgment.page_count}`;
  previousPage.disabled = page <= 1;
  nextPage.disabled = page >= state.judgment.page_count;
  openPdf.hidden = !state.pdfUrl;
  if (state.pdfUrl) openPdf.href = `${state.pdfUrl}#page=${page}`;

  if (state.pages.has(page)) {
    setStatus(sourceStatus, "");
    renderSource(state.pages.get(page), range);
    return;
  }
  const controller = new AbortController();
  state.source = controller;
  sourceBody.replaceChildren();
  setStatus(sourceStatus, "Opening source page…", "busy");
  try {
    const text = await api(judgmentPath(`pages/${page}`), { signal: controller.signal }, "text");
    if (state.source !== controller || !sourcePanel.open) return;
    state.pages.set(page, text);
    setStatus(sourceStatus, text.trim() ? "" : "This page has no extracted text.");
    renderSource(text, range);
  } catch (error) {
    if (state.source === controller && error.name !== "AbortError") setStatus(sourceStatus, error.message, "error");
  } finally {
    if (state.source === controller) state.source = null;
  }
}

function selectView(view) {
  for (const tab of tabs) {
    const active = tab.dataset.view === view;
    tab.setAttribute("aria-selected", String(active));
    tab.tabIndex = active ? 0 : -1;
    $(`#${tab.getAttribute("aria-controls")}`).hidden = !active;
  }
}

function selectAskMode(mode, focus) {
  const isQuestion = mode === "question";
  $("#question-tool").hidden = !isQuestion;
  $("#check-tool").hidden = isQuestion;
  for (const button of document.querySelectorAll(".ask-modes [data-ask-mode]")) {
    button.setAttribute("aria-pressed", String(button.dataset.askMode === mode));
  }
  if (focus) (isQuestion ? questionInput : checkInput).focus();
}

function spansOf(checked) {
  return Object.keys(citationStatuses).flatMap(status => checked[status].map(span => ({ ...span, status })));
}

function statusBadge(status) {
  return node("span", `check-badge badge-${status}`, citationStatuses[status]);
}

function closestNote(span, label) {
  const closest = span.closest;
  if (!closest) return null;
  const citation = state.ledger.find(entry => entry.id === closest.source_id);
  const occurrence = citation?.occurrences[0];
  const note = node("span", "closest-note", `${label} · `);
  note.append(sourceLink(`${closest.raw} (p. ${closest.pages.join(", ")})`, closest.pages[0], occurrence));
  return note;
}

function renderCitationText(bullet, copy, className = "bullet-text") {
  const paragraph = node("p", className);
  const spans = spansOf(bullet);
  const flagged = spans.filter(span => span.status !== "verified");
  const selected = spans.filter(span => span.status !== "verified" ||
    !flagged.some(flag => span.byte_start < flag.byte_end && flag.byte_start < span.byte_end));
  const bytes = encoder.encode(bullet.text);
  let offset = 0;
  selected.sort((left, right) => left.byte_start - right.byte_start || right.byte_end - left.byte_end);
  for (const span of selected) {
    if (span.byte_start < offset || span.byte_end > bytes.length) continue;
    paragraph.append(decoder.decode(bytes.subarray(offset, span.byte_start)));
    const raw = decoder.decode(bytes.subarray(span.byte_start, span.byte_end));
    if (span.status === "verified") {
      paragraph.append(citedText(raw, span));
    } else {
      const flag = span.status === "review" ? "inline-flag review-flag" : "inline-flag";
      paragraph.append(node("mark", `${span.status}-mark`, raw), node("span", flag, copy[span.status]));
      const closest = closestNote(span, copy.closest);
      if (closest) paragraph.append(" ", closest);
    }
    offset = span.byte_end;
  }
  paragraph.append(decoder.decode(bytes.subarray(offset)));
  return paragraph;
}

function renderCounts() {
  const stats = state.visibleBrief?.stats;
  $("#source-count").textContent = numbers.format(state.ledger.length);
  $("#used-count").textContent = stats ? numbers.format(stats.used_in_brief) : "—";
  const absent = $("#invented-count");
  absent.textContent = stats ? numbers.format(stats.invented) : "—";
  absent.classList.toggle("has-invented", Boolean(stats?.invented));
  const review = $("#review-count");
  review.textContent = stats ? numbers.format(stats.review) : "—";
  review.classList.toggle("has-review", Boolean(stats?.review));
  briefVerdict.hidden = !stats;
  if (!stats) return;

  const verdict = stats.invented
    ? `${numbers.format(stats.invented)} ${stats.invented === 1 ? "citation" : "citations"} absent from source`
    : "No invented citations";
  briefVerdict.textContent = stats.review ? `${verdict} · ${numbers.format(stats.review)} need review` : verdict;
  briefVerdict.dataset.state = stats.invented ? "invented" : stats.review ? "review" : "verified";
}

function bulletList(bullets, copy) {
  if (!bullets.length) return node("p", "section-empty", copy.empty);
  const list = node("ul", "brief-bullets");
  for (const bullet of bullets) {
    const item = node("li");
    item.append(renderCitationText(bullet, copy));
    if (bullet.evidence) {
      const source = node("div", "bullet-source");
      const passage = bullet.evidence;
      source.append(sourceLink(`${copy.source} · p. ${passage.page}`, passage.page, passage));
      if (bullet.grounding === "weak") source.append(node("span", "", copy.weak));
      item.append(source);
    }
    list.append(item);
  }
  return list;
}

function renderBrief(brief, language) {
  state.visibleBrief = brief;
  const audit = new Map();
  for (const key of sectionKeys) {
    for (const bullet of brief[key]) {
      for (const span of spansOf(bullet)) {
        const id = `${span.status}:${span.kind}:${searchText(span.raw)}`;
        if (!audit.has(id)) audit.set(id, span);
      }
    }
  }
  state.auditRows = [...audit.values()];
  const copy = labels[language];
  const heading = node("header", "case-heading");
  if (brief.case_title) {
    const title = node("h3");
    title.append(sourceLink(brief.case_title, brief.metadata_pages?.case_title));
    heading.append(title);
  }
  const metadata = node("ul", "case-meta");
  for (const key of ["court", "date", "bench"]) {
    if (!brief[key]) continue;
    const item = node("li");
    item.append(sourceLink(brief[key], brief.metadata_pages?.[key]));
    metadata.append(item);
  }
  if (metadata.children.length) heading.append(metadata);
  briefResults.replaceChildren();
  if (heading.children.length) briefResults.append(heading);
  briefResults.lang = language;
  for (const key of sectionKeys) {
    const section = node("section", "brief-section");
    section.append(node("h3", "", copy[key]));
    if (key === "arguments" && brief.arguments.length) {
      for (const side of ["petitioner", "respondent"]) {
        const bullets = brief.arguments.filter(bullet => bullet.side === side);
        section.append(node("h4", "", copy[side]), bulletList(bullets, copy));
      }
    } else {
      section.append(bulletList(brief[key], copy));
    }
    briefResults.append(section);
  }
  briefResults.hidden = false;
  printBrief.hidden = false;
  setStatus(briefStatus, "");
  renderCounts();
  if (state.ledgerView === "audit") renderLedger();
}

function stopBriefRequest() {
  state.summary?.abort();
  state.summary = null;
  clearInterval(state.timer);
  state.timer = null;
  briefTimer.textContent = "";
  delete briefResults.dataset.stale;
}

async function loadBrief(generate = false) {
  stopBriefRequest();
  generateBrief.hidden = true;
  for (const button of languageButtons) {
    button.setAttribute("aria-pressed", String(button.dataset.language === state.language));
  }
  if (!state.judgment) return;
  if (!state.aiAvailable) {
    setStatus(briefStatus, "The citation ledger and checker are ready. Configure OpenAI to generate a brief.");
    return;
  }
  const language = state.language;
  const cached = state.briefs.get(language);
  if (cached) {
    renderBrief(cached, language);
    return;
  }

  const controller = new AbortController();
  state.summary = controller;
  const title = language === "hi" ? "Hindi" : "English";
  const previous = state.visibleBrief ? " Showing the previous brief." : "";
  if (generate) {
    setStatus(briefStatus, `Writing and checking the ${title} brief…${previous}`, "thinking");
    if (state.visibleBrief) briefResults.dataset.stale = "true";
    const started = performance.now();
    const updateTime = () => { briefTimer.textContent = `${Math.floor((performance.now() - started) / 1000)}s`; };
    updateTime();
    state.timer = setInterval(updateTime, 1000);
  } else {
    setStatus(briefStatus, `Checking for a saved ${title} brief…`, "busy");
  }
  generateBrief.textContent = "Generate brief";
  try {
    const query = new URLSearchParams({ lang: language });
    const brief = await api(judgmentPath(`summarise?${query}`), {
      method: generate ? "POST" : "GET", signal: controller.signal, cache: "no-store",
    });
    if (state.summary !== controller) return;
    if (brief) {
      state.briefs.set(language, brief);
      renderBrief(brief, language);
    } else {
      setStatus(briefStatus, state.visibleBrief
        ? `Generate the ${title} brief for this selection.${previous}`
        : `Ready to generate the ${title} brief.`);
      generateBrief.hidden = false;
    }
  } catch (error) {
    if (state.summary !== controller || error.name === "AbortError") return;
    setStatus(briefStatus, error.message + previous, "error");
    generateBrief.textContent = "Retry brief";
    generateBrief.hidden = false;
  } finally {
    if (state.summary === controller) stopBriefRequest();
  }
}

function searchText(text) {
  return text.replace(/\s+/g, " ").trim().toLowerCase();
}

function kindGroup(kind) {
  if (caseKinds.has(kind)) return "cases";
  if (statuteKinds.has(kind)) return "statutes";
  return "other";
}

function addFilters(container, options, select) {
  for (const [key, label] of Object.entries(options)) {
    const chip = node("button", "chip");
    chip.type = "button";
    chip.dataset.filter = key;
    chip.dataset.label = label;
    chip.addEventListener("click", () => {
      select(key);
      renderLedger();
    });
    container.append(chip);
  }
}

function updateFilters(container, rows, selected, group) {
  const counts = new Map();
  for (const row of rows) {
    const key = group(row);
    counts.set(key, (counts.get(key) || 0) + 1);
  }
  for (const chip of container.children) {
    const key = chip.dataset.filter;
    chip.textContent = `${chip.dataset.label} (${numbers.format(key === "all" ? rows.length : counts.get(key) || 0)})`;
    chip.setAttribute("aria-pressed", String(selected === key));
  }
}

function renderLedgerRow(citation, page) {
  const row = node("li", "ledger-item");
  const occurrences = citation.occurrences.filter(hit => !page || hit.page === page);
  const first = occurrences[0];
  const title = node("p", "citation-title");
  title.append(sourceLink(citation.raw.replace(/\s+/g, " "), first?.page, first));
  if (citation.suggested) title.append(node("span", "check-badge badge-verified", "Found with AI"));
  const meta = node("div", "ledger-meta");
  const pageLinks = node("span", "page-links");
  pageLinks.append(kindLabels[citation.kind] || "Citation");
  const perPage = new Map();
  for (const occurrence of occurrences) {
    if (!perPage.has(occurrence.page)) perPage.set(occurrence.page, occurrence);
  }
  for (const [number, occurrence] of perPage) pageLinks.append(sourceLink(`p. ${number}`, number, occurrence));
  meta.append(pageLinks, kanoonLink("Kanoon ↗", citation.kanoon_url, "source-link", citation.raw));
  row.append(title, meta);
  if (first) row.append(node("blockquote", "excerpt", first.context));
  if (occurrences.length > 1) {
    const details = node("details", "occurrences");
    details.append(node("summary", "", `More occurrences (${occurrences.length - 1})`));
    const list = node("ol");
    for (const occurrence of occurrences.slice(1)) {
      const item = node("li");
      item.append(sourceLink(`p. ${occurrence.page}`, occurrence.page, occurrence), node("blockquote", "excerpt", occurrence.context));
      list.append(item);
    }
    details.append(list);
    row.append(details);
  }
  return row;
}

function renderStatusRow(span, className) {
  const row = node("li", className);
  const title = node("p", "citation-title");
  title.append(statusBadge(span.status), span.status === "verified" ? citedText(span.raw, span) : document.createTextNode(span.raw));
  row.append(title);
  const direct = span.status === "verified" ? occurrenceFor(span) : null;
  const closest = closestNote(span, "Closest in judgment");
  if (closest) row.append(closest);
  const source = direct ?? state.ledger.find(entry => entry.id === span.closest?.source_id)?.occurrences[0];
  if (source) {
    const excerpt = node("blockquote", "excerpt");
    excerpt.append(sourceLink(`p. ${source.page}`, source.page, source), " · ", source.context);
    row.append(excerpt);
  }
  return row;
}

function renderLedger() {
  const audit = state.ledgerView === "audit";
  for (const button of ledgerViews) button.setAttribute("aria-pressed", String(button.dataset.ledgerView === state.ledgerView));
  $("#source-filters").hidden = audit;
  auditFilters.hidden = !audit;
  suggestButton.hidden = audit || !state.aiAvailable;
  suggestButton.disabled = Boolean(state.suggest);
  suggestStatus.hidden = audit;
  rejectedSuggestions.hidden = audit || !$("#rejected-list").children.length;

  let rows;
  let empty;
  if (audit) {
    updateFilters(auditFilters, state.auditRows, state.auditFilter, row => row.status);
    rows = state.auditRows.filter(row => state.auditFilter === "all" || state.auditFilter === row.status)
      .map(row => renderStatusRow(row, "ledger-item"));
    empty = state.visibleBrief ? "No citations match this audit filter." : "Generate a brief to audit its citations.";
  } else {
    const text = searchText(ledgerFilter.value);
    const page = Number(pageFilter.value);
    const matches = state.ledger.filter(citation => searchText(citation.raw).includes(text) &&
      (!page || citation.occurrences.some(hit => hit.page === page)));
    updateFilters(kindFilters, matches, state.kind, row => kindGroup(row.kind));
    rows = matches.filter(row => state.kind === "all" || state.kind === kindGroup(row.kind))
      .map(row => renderLedgerRow(row, page));
    empty = state.ledger.length ? "No citations match these filters." : "No citations were found in the supported formats.";
  }
  const fragment = document.createDocumentFragment();
  for (const row of rows) fragment.append(row);
  ledgerList.replaceChildren(fragment);
  ledgerList.hidden = !rows.length;
  ledgerMessage.hidden = Boolean(rows.length);
  ledgerMessage.textContent = rows.length ? "" : empty;
}

function clearAnswer() {
  state.question?.abort();
  state.question = null;
  askButton.disabled = false;
  questionResults.replaceChildren();
  questionResults.hidden = true;
  setStatus(questionStatus, state.aiAvailable ? "" : "Paste an exact citation to find its source.");
}

function showJudgment(judgment, name, file) {
  stopBriefRequest();
  state.check?.abort();
  state.check = null;
  state.suggest?.abort();
  state.suggest = null;
  state.source?.abort();
  state.source = null;
  state.sourceOpener = null;
  sourcePanel.close();
  sourceEmpty.hidden = false;
  state.pages.clear();
  if (state.pdfUrl) URL.revokeObjectURL(state.pdfUrl);
  state.pdfUrl = file && /\.pdf$/i.test(file.name) ? URL.createObjectURL(file) : null;
  state.judgment = judgment;
  state.ledger = judgment.citations.slice();
  state.ledgerView = "source";
  state.kind = "all";
  state.auditFilter = "all";
  state.auditRows = [];
  state.briefs.clear();
  state.visibleBrief = null;
  state.language = "en";
  fileName.textContent = name;
  fileName.title = name;
  fileDetails.textContent = `${numbers.format(judgment.page_count)} ${judgment.page_count === 1 ? "page" : "pages"}`;
  chooseFile.textContent = "Replace file";
  document.body.classList.add("has-judgment");
  workspace.hidden = false;
  $("#languages").hidden = false;
  briefResults.replaceChildren();
  briefResults.hidden = true;
  printBrief.hidden = true;
  ledgerFilter.value = "";
  pageFilter.value = "";
  pageFilter.max = judgment.page_count;
  setStatus(suggestStatus, "");
  $("#rejected-list").replaceChildren();
  rejectedSuggestions.open = false;
  questionInput.value = "";
  clearAnswer();
  checkInput.value = "";
  checkButton.disabled = false;
  checkResults.replaceChildren();
  checkResults.hidden = true;
  setStatus(checkStatus, "");
  selectAskMode("question", false);
  selectView("brief");
  renderCounts();
  renderLedger();
  void loadBrief();
}

async function loadJudgment(file) {
  if (file && !/\.(pdf|txt)$/i.test(file.name)) {
    setStatus(uploadStatus, "Choose a PDF or a UTF-8 .txt file.", "error");
    return;
  }
  if (file?.size > fileLimit) {
    setStatus(uploadStatus, "The maximum file size is 20 MB.", "error");
    return;
  }
  state.upload?.abort();
  const controller = new AbortController();
  state.upload = controller;
  setStatus(uploadStatus, "Extracting text and citations…", "busy");
  let body;
  if (file) {
    body = new FormData();
    body.append("file", file);
  }
  try {
    const judgment = await api(file ? "/api/judgments" : "/api/demo", {
      method: "POST", body, signal: controller.signal,
    });
    if (state.upload !== controller) return;
    showJudgment(judgment, file?.name || "River School v. District Board · Demo", file);
    setStatus(uploadStatus, "");
  } catch (error) {
    if (state.upload !== controller || error.name === "AbortError") return;
    setStatus(uploadStatus, error.message, "error");
    if (!state.judgment) fileDetails.textContent = fileHint;
  } finally {
    if (state.upload === controller) state.upload = null;
  }
}

function passageList(passages) {
  const list = node("ol", "passage-list");
  for (const passage of passages) {
    const item = node("li");
    item.append(sourceLink(`p. ${passage.page}`, passage.page, passage));
    if (passage.role === "submission") item.append(" · Counsel submission");
    item.append(node("blockquote", "excerpt", passage.text));
    list.append(item);
  }
  return list;
}

function renderAnswer(result) {
  const answer = result.withheld
    ? node("p", "answer-text", "Answer withheld for lack of source evidence.")
    : renderCitationText({ ...result, text: result.answer }, labels.en, "answer-text");
  questionResults.replaceChildren(answer);
  for (const status of ["review", "invented"]) {
    const flags = [...new Set(result[status].map(span => span.raw))];
    if (flags.length) questionResults.append(node("p", "closest-note", `${citationStatuses[status]} · ${flags.join(", ")}`));
  }
  const used = result.passages.filter(passage => result.passage_ids.includes(passage.id));
  if (result.model && used.length) {
    const support = node("section", "supporting");
    support.append(node("h3", "", "Supporting passages"), passageList(used));
    questionResults.append(support);
  } else if (used.length) {
    const source = used[0];
    questionResults.append(sourceLink(`Source · p. ${source.page}`, source.page, source));
  }
  const other = result.passages.filter(passage => !result.passage_ids.includes(passage.id));
  if (other.length) {
    const details = node("details", "retrieved");
    details.open = result.withheld;
    details.append(node("summary", "", `Retrieved passages (${other.length})`), passageList(other));
    questionResults.append(details);
  }
  questionResults.hidden = false;
}

questionForm.addEventListener("submit", async event => {
  event.preventDefault();
  const question = questionInput.value.trim();
  if (!state.judgment || state.question || !question) return;
  const controller = new AbortController();
  state.question = controller;
  askButton.disabled = true;
  questionResults.hidden = true;
  setStatus(questionStatus, "Finding relevant passages…", "thinking");
  try {
    const result = await api(judgmentPath("ask"), postJson({ question }, controller.signal));
    if (state.question !== controller) return;
    setStatus(questionStatus, "");
    renderAnswer(result);
  } catch (error) {
    if (state.question === controller && error.name !== "AbortError") setStatus(questionStatus, error.message, "error");
  } finally {
    if (state.question === controller) {
      state.question = null;
      askButton.disabled = false;
    }
  }
});

checkForm.addEventListener("submit", async event => {
  event.preventDefault();
  const value = checkInput.value.trim();
  if (!state.judgment || state.check || !value) return;
  const controller = new AbortController();
  state.check = controller;
  checkButton.disabled = true;
  checkResults.hidden = true;
  setStatus(checkStatus, "Checking the judgment…", "busy");
  try {
    const result = await api(judgmentPath("check"), postJson({ text: value }, controller.signal));
    if (state.check !== controller) return;
    const spans = spansOf(result).sort((left, right) => left.byte_start - right.byte_start);
    checkResults.replaceChildren(...spans.map(span => renderStatusRow(span, "check-item")));
    checkResults.hidden = !spans.length;
    setStatus(checkStatus, spans.length ? "" : "No citation in a supported format was found in that text.");
  } catch (error) {
    if (state.check === controller && error.name !== "AbortError") setStatus(checkStatus, error.message, "error");
  } finally {
    if (state.check === controller) {
      state.check = null;
      checkButton.disabled = false;
    }
  }
});

suggestButton.addEventListener("click", async () => {
  if (!state.judgment || state.suggest || !state.aiAvailable) return;
  const controller = new AbortController();
  state.suggest = controller;
  suggestButton.disabled = true;
  setStatus(suggestStatus, "Finding missed citations and checking them against the judgment…", "busy");
  try {
    const report = await api(judgmentPath("suggest"), { method: "POST", signal: controller.signal });
    if (state.suggest !== controller) return;
    state.ledger.push(...report.found.map(citation => ({ ...citation, suggested: true })));
    const counts = [
      `${report.found.length} added`, `${report.duplicates} already in the ledger`, `${report.rejected.length} rejected`,
    ];
    setStatus(suggestStatus, counts.join(" · "));
    $("#rejected-summary").textContent = `Rejected suggestions (${report.rejected.length})`;
    $("#rejected-list").replaceChildren(...report.rejected.map(text => node("li", "", text)));
    renderCounts();
    renderLedger();
  } catch (error) {
    if (state.suggest === controller && error.name !== "AbortError") setStatus(suggestStatus, error.message, "error");
  } finally {
    if (state.suggest === controller) {
      state.suggest = null;
      suggestButton.disabled = false;
    }
  }
});

addFilters(kindFilters, { all: "All", cases: "Cases", statutes: "Statutes", other: "Other" }, value => { state.kind = value; });
addFilters(auditFilters, { all: "All", ...citationStatuses }, value => { state.auditFilter = value; });
ledgerFilter.addEventListener("input", renderLedger);
pageFilter.addEventListener("input", renderLedger);
for (const button of ledgerViews) {
  button.addEventListener("click", () => {
    state.ledgerView = button.dataset.ledgerView;
    renderLedger();
  });
}
for (const [index, tab] of tabs.entries()) {
  tab.addEventListener("click", () => selectView(tab.dataset.view));
  tab.addEventListener("keydown", event => {
    const keys = {
      ArrowLeft: (index + tabs.length - 1) % tabs.length,
      ArrowRight: (index + 1) % tabs.length,
      Home: 0,
      End: tabs.length - 1,
    };
    if (!Object.hasOwn(keys, event.key)) return;
    event.preventDefault();
    const next = tabs[keys[event.key]];
    selectView(next.dataset.view);
    next.focus();
  });
}
for (const button of document.querySelectorAll("[data-ask-mode]")) {
  button.addEventListener("click", () => {
    if (button.hasAttribute("data-go-ask")) selectView("ask");
    selectAskMode(button.dataset.askMode, button.hasAttribute("data-go-ask"));
  });
}
for (const button of document.querySelectorAll("[data-starter]")) {
  button.addEventListener("click", () => {
    questionInput.value = button.dataset.starter;
    questionInput.focus();
  });
}

$("#close-source").addEventListener("click", () => sourcePanel.close());
sourcePanel.addEventListener("keydown", event => {
  if (event.key === "Escape" && !mobile.matches) sourcePanel.close();
});
previousPage.addEventListener("click", () => void openPage(state.openPage - 1));
nextPage.addEventListener("click", () => void openPage(state.openPage + 1));
sourcePanel.addEventListener("close", () => {
  if (sourcePanel.open) return;
  state.source?.abort();
  state.source = null;
  sourceEmpty.hidden = false;
  if (state.sourceOpener?.isConnected) state.sourceOpener.focus({ preventScroll: true });
  state.sourceOpener = null;
});
mobile.addEventListener("change", () => {
  if (!sourcePanel.open) return;
  sourcePanel.close();
  showSource();
});

chooseFile.addEventListener("click", () => fileInput.click());
fileInput.addEventListener("change", () => {
  if (fileInput.files[0]) void loadJudgment(fileInput.files[0]);
  fileInput.value = "";
});
$("#demo-button").addEventListener("click", () => void loadJudgment());
dropZone.addEventListener("dragover", event => {
  if (!event.dataTransfer.types.includes("Files")) return;
  event.preventDefault();
  event.dataTransfer.dropEffect = "copy";
  dropZone.classList.add("is-dragging");
});
dropZone.addEventListener("dragleave", event => {
  if (!dropZone.contains(event.relatedTarget)) dropZone.classList.remove("is-dragging");
});
dropZone.addEventListener("drop", event => {
  event.preventDefault();
  dropZone.classList.remove("is-dragging");
  const files = event.dataTransfer.files;
  if (files.length > 1) {
    setStatus(uploadStatus, "Upload one judgment at a time.", "error");
  } else if (files.length === 1) {
    void loadJudgment(files[0]);
  }
});
generateBrief.addEventListener("click", () => void loadBrief(true));
printBrief.addEventListener("click", () => window.print());
for (const button of languageButtons) {
  button.addEventListener("click", () => {
    if (button.dataset.language === state.language) return;
    state.language = button.dataset.language;
    void loadBrief();
  });
}
void loadAiAvailability();

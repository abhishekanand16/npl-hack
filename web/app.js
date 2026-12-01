const chooseFile = document.querySelector("#choose-file");
const fileInput = document.querySelector("#file-input");
const dropZone = document.querySelector("#drop-zone");
const fileName = document.querySelector("#file-name");
const fileDetails = document.querySelector("#file-details");
const uploadStatus = document.querySelector("#upload-status");
const modelSelect = document.querySelector("#model-select");
const modelHint = document.querySelector("#model-hint");
const ledgerList = document.querySelector("#ledger-list");
const ledgerMessage = document.querySelector("#ledger-message");
const metrics = document.querySelector("#metrics");
const sourceCount = document.querySelector("#source-count");
const usedCount = document.querySelector("#used-count");
const inventedCount = document.querySelector("#invented-count");
const reviewCount = document.querySelector("#review-count");
const suggestButton = document.querySelector("#suggest-button");
const suggestHint = document.querySelector("#suggest-hint");
const suggestStatus = document.querySelector("#suggest-status");
const rejectedSuggestions = document.querySelector("#rejected-suggestions");
const rejectedSummary = document.querySelector("#rejected-summary");
const rejectedList = document.querySelector("#rejected-list");
const checker = document.querySelector("#checker");
const checkForm = document.querySelector("#check-form");
const checkInput = document.querySelector("#check-input");
const checkButton = document.querySelector("#check-button");
const checkStatus = document.querySelector("#check-status");
const checkResults = document.querySelector("#check-results");
const languageButtons = [...document.querySelectorAll("[data-language]")];
const briefStatus = document.querySelector("#brief-status");
const briefResults = document.querySelector("#brief-results");
const retryBrief = document.querySelector("#retry-brief");
const questionSection = document.querySelector("#questions");
const questionForm = document.querySelector("#question-form");
const questionInput = document.querySelector("#question-input");
const askButton = document.querySelector("#ask-button");
const questionStatus = document.querySelector("#question-status");
const questionResults = document.querySelector("#question-results");

const fileLimit = 20 * 1024 * 1024;
const encoder = new TextEncoder();
const decoder = new TextDecoder();
const numbers = new Intl.NumberFormat();
const kindLabels = {
  reporter: "Reporter", neutral: "Neutral citation", manu: "MANU identifier",
  party: "Case name", statute: "Statute", act: "Act", article: "Constitution", court_rule: "Court rule",
  case_number: "Case number",
};
const labels = {
  en: {
    facts: "Facts", issues: "Issues", arguments: "Arguments", decision: "Decision", reasoning: "Reasoning",
    petitioner: "Petitioner / appellant", respondent: "Respondent", empty: "No points in the brief.",
    source: "Source", weak: "Weak match", invented: "Invented",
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
  judgment: null,
  language: "en",
  briefs: new Map(),
  upload: null,
  summary: null,
  question: null,
  suggest: null,
  aiFound: 0,
};

function node(tag, className, text) {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text !== undefined) element.textContent = text;
  return element;
}

function setStatus(element, message, status = "") {
  element.textContent = message;
  element.dataset.state = status;
}

async function api(path, options) {
  const response = await fetch(path, options);
  const body = await response.json().catch(() => null);
  if (!response.ok) {
    const fallback = response.status === 413 ? "The maximum file size is 20 MB." : "The request could not be completed. Try again.";
    throw new Error(body?.error || fallback);
  }
  if (!body) throw new Error("The server returned a response NyayaBrief could not read.");
  return body;
}

async function loadModelOptions() {
  try {
    const models = await api("/api/models", { cache: "no-store" });
    for (const option of modelSelect.options) {
      if (option.value === "auto") continue;
      const model = models[option.value];
      option.disabled = !model;
      option.textContent += model ? ` · ${model}` : " · API key needed";
    }
    if (models.gemini && models.openai) {
      setStatus(modelHint, "Auto tries Gemini first, then OpenAI if needed.");
    } else if (models.gemini || models.openai) {
      setStatus(modelHint, `Auto uses ${models.gemini ? "Gemini" : "OpenAI"}.`);
    } else {
      setStatus(modelHint, "Add a Gemini or OpenAI key in .env to enable generation.");
    }
  } catch {
    setStatus(modelHint, "Model choices could not be loaded. Refresh to try again.", "error");
  }
}

function kanoonLink(text, url, className, citation = text) {
  if (!url?.startsWith("https://indiankanoon.org/search/?formInput=")) {
    return document.createTextNode(text);
  }
  const link = node("a", className, text);
  link.href = url;
  link.target = "_blank";
  link.rel = "noopener noreferrer";
  link.setAttribute("aria-label", `Search Indian Kanoon for ${citation} (opens in a new tab)`);
  return link;
}

function setCounts(stats) {
  metrics.hidden = !state.judgment;
  sourceCount.textContent = state.judgment ? numbers.format(state.judgment.citations.length + state.aiFound) : "—";
  usedCount.textContent = stats ? numbers.format(stats.used_in_brief) : "—";
  inventedCount.textContent = stats ? numbers.format(stats.invented) : "—";
  inventedCount.classList.toggle("has-invented", Boolean(stats?.invented));
  reviewCount.textContent = stats ? numbers.format(stats.review ?? 0) : "—";
  reviewCount.classList.toggle("has-review", Boolean(stats?.review));
}

function renderLedger(citations) {
  ledgerList.replaceChildren();
  ledgerList.hidden = citations.length === 0;
  ledgerMessage.hidden = citations.length > 0;
  ledgerMessage.textContent = "No citations in the supported formats were found in this judgment.";
  const rows = document.createDocumentFragment();
  for (const citation of citations) {
    const raw = citation.raw.replace(/\s+/g, " ").trim();
    const row = node("li", "ledger-item");
    const meta = node("div", "ledger-meta");
    const pageLabel = citation.pages.length === 1 ? "p." : "pp.";
    meta.append(
      node("span", "ledger-pages", `${kindLabels[citation.kind] || "Citation"} · ${pageLabel} ${citation.pages.join(", ")}`),
      kanoonLink("Kanoon ↗", citation.kanoon_url, "ledger-link", raw),
    );
    row.append(node("p", "ledger-citation", raw), meta);
    if (citation.context) {
      const evidence = node("details", "evidence");
      evidence.append(node("summary", "", `Source · p. ${citation.pages[0]}`), node("blockquote", "", citation.context));
      row.append(evidence);
    }
    rows.append(row);
  }
  ledgerList.append(rows);
}

function renderCitationText(bullet, copy, className = "bullet-text") {
  const paragraph = node("p", className);
  const flagged = bullet.invented.map(span => ({ ...span, status: "invented" }))
    .concat((bullet.review || []).map(span => ({ ...span, status: "review" })));
  const overlaps = span => flagged.some(flag => span.byte_start < flag.byte_end && flag.byte_start < span.byte_end);
  const spans = flagged.concat(bullet.verified.filter(span => !overlaps(span)));
  if (spans.length === 0) {
    paragraph.textContent = bullet.text;
    return paragraph;
  }

  const bytes = encoder.encode(bullet.text);
  let offset = 0;
  spans.sort((left, right) => left.byte_start - right.byte_start || right.byte_end - left.byte_end);
  for (const span of spans) {
    if (span.byte_start < offset || span.byte_end > bytes.length) continue;
    paragraph.append(decoder.decode(bytes.subarray(offset, span.byte_start)));
    const raw = decoder.decode(bytes.subarray(span.byte_start, span.byte_end));
    if (span.status === "invented") {
      paragraph.append(node("mark", "invented-mark", raw), node("span", "inline-flag", copy.invented));
    } else if (span.status === "review") {
      const mark = node("mark", "review-mark", raw);
      const closest = span.closest ? `${copy.closest}: ${span.closest.raw} (p. ${span.closest.pages.join(", ")})` : "";
      mark.title = closest;
      paragraph.append(mark, node("span", "inline-flag review-flag", copy.review));
      if (closest) paragraph.append(node("span", "closest-note", ` (${closest})`));
    } else {
      paragraph.append(kanoonLink(raw, span.kanoon_url, "verified-citation"));
    }
    offset = span.byte_end;
  }
  paragraph.append(decoder.decode(bytes.subarray(offset)));
  return paragraph;
}

function bulletList(bullets, copy) {
  if (!bullets.length) return node("p", "section-empty", copy.empty);
  const list = node("ul", "brief-bullets");
  for (const bullet of bullets) {
    const item = node("li");
    item.append(renderCitationText(bullet, copy));
    if (bullet.evidence) {
      const details = node("details", "evidence");
      const summary = node("summary", "", `${copy.source} · p. ${bullet.evidence.page}`);
      if (bullet.grounding === "weak") summary.append(node("span", "evidence-tag", copy.weak));
      details.append(summary, node("blockquote", "", bullet.evidence.text));
      item.append(details);
    }
    list.append(item);
  }
  return list;
}

function renderBrief(brief, language) {
  const copy = labels[language];
  briefResults.replaceChildren();
  briefResults.lang = language;
  if (brief.case_title || brief.court || brief.date || brief.bench) {
    const heading = node("header", "case-heading");
    if (brief.case_title) heading.append(node("h3", "", brief.case_title));
    const metadata = [brief.court, brief.date, brief.bench].filter(Boolean);
    if (metadata.length) {
      const list = node("ul", "case-meta");
      for (const field of metadata) list.append(node("li", "", field));
      heading.append(list);
    }
    briefResults.append(heading);
  }
  for (const key of ["facts", "issues", "arguments", "decision", "reasoning"]) {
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
  setCounts(brief.stats);
}

function updateLanguages() {
  for (const button of languageButtons) {
    button.disabled = !state.judgment;
    button.setAttribute("aria-pressed", String(button.dataset.language === state.language));
  }
}

async function loadBrief(language = state.language) {
  if (!state.judgment) return;
  state.language = language;
  updateLanguages();
  state.summary?.abort();
  state.summary = null;
  retryBrief.hidden = true;
  const model = modelSelect.value;
  const cacheKey = `${model}:${language}`;
  const cached = state.briefs.get(cacheKey);
  if (cached) {
    setStatus(briefStatus, "");
    renderBrief(cached, language);
    return;
  }

  const controller = new AbortController();
  state.summary = controller;
  briefResults.hidden = true;
  setCounts(null);
  const writing = language === "hi" ? "Writing and checking the Hindi brief…" : "Writing and checking the brief…";
  setStatus(briefStatus, writing, "busy");
  try {
    const params = new URLSearchParams({ lang: language, model });
    const brief = await api(`/api/judgments/${state.judgment.id}/summarise?${params}`, { method: "POST", signal: controller.signal });
    if (state.summary !== controller) return;
    state.briefs.set(cacheKey, brief);
    renderBrief(brief, language);
    setStatus(briefStatus, "");
  } catch (error) {
    if (state.summary !== controller || error.name === "AbortError") return;
    setStatus(briefStatus, error.message, "error");
    retryBrief.hidden = false;
  } finally {
    if (state.summary === controller) state.summary = null;
  }
}

function clearAnswer() {
  state.question?.abort();
  state.question = null;
  askButton.disabled = false;
  questionResults.hidden = true;
  setStatus(questionStatus, "");
}

async function uploadFile(file) {
  if (!/\.(pdf|txt)$/i.test(file.name)) {
    setStatus(uploadStatus, "Choose a PDF or a UTF-8 .txt file.", "error");
    return;
  }
  if (file.size > fileLimit) {
    setStatus(uploadStatus, "The maximum file size is 20 MB.", "error");
    return;
  }
  state.upload?.abort();
  state.summary?.abort();
  clearAnswer();
  const controller = new AbortController();
  state.upload = controller;
  state.summary = null;
  state.judgment = null;
  state.briefs.clear();
  updateLanguages();
  setCounts(null);
  chooseFile.textContent = "Choose file";
  fileName.textContent = file.name;
  fileDetails.textContent = "Reading the judgment";
  ledgerList.hidden = true;
  ledgerMessage.hidden = false;
  ledgerMessage.textContent = "Extracting source citations…";
  briefResults.hidden = true;
  retryBrief.hidden = true;
  questionSection.hidden = true;
  questionInput.value = "";
  checker.hidden = true;
  checkResults.hidden = true;
  state.suggest?.abort();
  state.suggest = null;
  state.aiFound = 0;
  suggestButton.hidden = true;
  suggestButton.disabled = false;
  suggestHint.hidden = true;
  rejectedSuggestions.hidden = true;
  setStatus(suggestStatus, "");
  checkInput.value = "";
  setStatus(checkStatus, "");
  setStatus(briefStatus, "Waiting for text extraction.");
  setStatus(uploadStatus, "Extracting text and citations…", "busy");

  const form = new FormData();
  form.append("file", file);
  try {
    const judgment = await api("/api/judgments", { method: "POST", body: form, signal: controller.signal });
    if (state.upload !== controller) return;
    state.judgment = judgment;
    const pages = judgment.page_count === 1 ? "page" : "pages";
    fileDetails.textContent = `${numbers.format(judgment.page_count)} ${pages} · ${numbers.format(judgment.char_count)} characters`;
    chooseFile.textContent = "Replace file";
    setStatus(uploadStatus, "");
    renderLedger(judgment.citations);
    updateLanguages();
    questionSection.hidden = false;
    checker.hidden = false;
    suggestButton.hidden = false;
    suggestHint.hidden = false;
    void loadBrief();
  } catch (error) {
    if (state.upload !== controller || error.name === "AbortError") return;
    setStatus(uploadStatus, error.message, "error");
    fileDetails.textContent = "PDF or UTF-8 text · up to 20 MB";
    ledgerMessage.textContent = "Source citations will appear here after a readable upload.";
    setStatus(briefStatus, "Upload a judgment to start.");
  } finally {
    if (state.upload === controller) state.upload = null;
  }
}

function renderAnswer(result) {
  const answer = result.withheld
    ? node("p", "answer-text", "Not stated in this judgment.")
    : renderCitationText({ text: result.answer, invented: [], review: [], verified: result.verified }, labels.en, "answer-text");
  questionResults.replaceChildren(answer);
  if (result.invented.length) {
    const citations = [...new Set(result.invented.map(span => span.raw))];
    questionResults.append(node("p", "rejected-citations", `Invented citations in the withheld answer: ${citations.join(", ")}`));
  }
  if (result.review?.length) {
    const citations = [...new Set(result.review.map(span => span.raw))];
    questionResults.append(node("p", "rejected-citations", `Withheld because these citations only nearly match the judgment: ${citations.join(", ")}`));
  }
  if (result.passages.length) {
    const details = node("details", "passages");
    details.open = result.withheld;
    details.append(node("summary", "", `Retrieved passages (${result.passages.length})`));
    const list = node("ol", "passage-list");
    for (const passage of result.passages) {
      const item = node("li");
      const used = result.passage_ids.includes(passage.id) ? " · Used in answer" : "";
      const weak = passage.score < 0.15 ? " · Weak match" : "";
      item.append(node("span", "", `p. ${passage.page}${used}${weak}`), node("blockquote", "", passage.text));
      list.append(item);
    }
    details.append(list);
    questionResults.append(details);
  }
  questionResults.hidden = false;
}

questionForm.addEventListener("submit", async event => {
  event.preventDefault();
  if (!state.judgment || state.question) return;
  const question = questionInput.value.trim();
  if (!question) {
    setStatus(questionStatus, "Enter a question about the uploaded judgment.", "error");
    questionInput.focus();
    return;
  }
  const controller = new AbortController();
  state.question = controller;
  askButton.disabled = true;
  questionResults.hidden = true;
  setStatus(questionStatus, "Finding relevant passages…", "busy");
  try {
    const result = await api(`/api/judgments/${state.judgment.id}/ask`, {
      method: "POST", headers: { "content-type": "application/json" },
      body: JSON.stringify({ question, model: modelSelect.value }), signal: controller.signal,
    });
    if (state.question !== controller) return;
    setStatus(questionStatus, "");
    renderAnswer(result);
  } catch (error) {
    if (state.question !== controller || error.name === "AbortError") return;
    setStatus(questionStatus, error.message, "error");
  } finally {
    if (state.question === controller) {
      state.question = null;
      askButton.disabled = false;
    }
  }
});

function renderSuggestions(report) {
  const rows = document.createDocumentFragment();
  for (const citation of report.found) {
    const row = node("li", "ledger-item ai-found");
    const meta = node("div", "ledger-meta");
    meta.append(
      node("span", "ledger-pages", `AI-found · verified in text · p. ${citation.page}`),
      kanoonLink("Kanoon ↗", citation.kanoon_url, "ledger-link", citation.raw),
    );
    const evidence = node("details", "evidence");
    evidence.append(node("summary", "", `Source · p. ${citation.page}`), node("blockquote", "", citation.context));
    row.append(node("p", "ledger-citation", citation.raw), meta, evidence);
    rows.append(row);
  }
  ledgerList.append(rows);
  ledgerList.hidden = ledgerList.children.length === 0;
  ledgerMessage.hidden = !ledgerList.hidden;
  const parts = [`${report.found.length} new citation${report.found.length === 1 ? "" : "s"} added`];
  if (report.duplicates) parts.push(`${report.duplicates} already in the ledger`);
  parts.push(`${report.rejected.length} rejected as not in the judgment`);
  setStatus(suggestStatus, `${parts.join(" · ")}.`);
  rejectedList.replaceChildren(...report.rejected.map(text => node("li", "", text)));
  rejectedSummary.textContent = `Rejected AI suggestions (${report.rejected.length})`;
  rejectedSuggestions.hidden = report.rejected.length === 0;
}

suggestButton.addEventListener("click", async () => {
  if (!state.judgment || state.suggest) return;
  const controller = new AbortController();
  state.suggest = controller;
  suggestButton.disabled = true;
  setStatus(suggestStatus, "Asking the AI for missed citations and checking each against the text…", "busy");
  try {
    const report = await api(`/api/judgments/${state.judgment.id}/suggest?model=${encodeURIComponent(modelSelect.value)}`, {
      method: "POST", signal: controller.signal,
    });
    if (state.suggest !== controller) return;
    state.aiFound = report.found.length;
    sourceCount.textContent = numbers.format(state.judgment.citations.length + state.aiFound);
    renderSuggestions(report);
    suggestButton.hidden = true;
    suggestHint.hidden = true;
  } catch (error) {
    if (state.suggest !== controller || error.name === "AbortError") return;
    setStatus(suggestStatus, error.message, "error");
    suggestButton.disabled = false;
  } finally {
    if (state.suggest === controller) state.suggest = null;
  }
});

function renderCheck(result) {
  checkResults.replaceChildren();
  const rows = [
    ...result.verified.map(span => ({ span, status: "verified", label: "Verified" })),
    ...result.review.map(span => ({ span, status: "review", label: "Needs review" })),
    ...result.invented.map(span => ({ span, status: "invented", label: "Not in this judgment" })),
  ].sort((left, right) => left.span.byte_start - right.span.byte_start);
  if (!rows.length) {
    setStatus(checkStatus, "No citation in a supported format was found in that text.", "error");
    checkResults.hidden = true;
    return;
  }
  for (const { span, status, label } of rows) {
    const item = node("li", `check-item check-${status}`);
    const badge = node("span", "check-badge", label);
    const raw = status === "verified" ? kanoonLink(span.raw, span.kanoon_url, "verified-citation") : node("span", "", span.raw);
    item.append(badge, raw);
    const source = span.source_id ? state.judgment.citations.find(citation => citation.id === span.source_id) : null;
    if (source) item.append(node("p", "check-detail", `p. ${source.pages.join(", ")} · ${source.context}`));
    if (span.closest) item.append(node("p", "check-detail", `Closest in judgment: ${span.closest.raw} (p. ${span.closest.pages.join(", ")})`));
    checkResults.append(item);
  }
  setStatus(checkStatus, "");
  checkResults.hidden = false;
}

checkForm.addEventListener("submit", async event => {
  event.preventDefault();
  if (!state.judgment) return;
  const text = checkInput.value.trim();
  if (!text) {
    setStatus(checkStatus, "Paste a citation to check.", "error");
    checkInput.focus();
    return;
  }
  checkButton.disabled = true;
  setStatus(checkStatus, "Checking…", "busy");
  try {
    const result = await api(`/api/judgments/${state.judgment.id}/check`, {
      method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ text }),
    });
    renderCheck(result);
  } catch (error) {
    setStatus(checkStatus, error.message, "error");
  } finally {
    checkButton.disabled = false;
  }
});

chooseFile.addEventListener("click", () => fileInput.click());
fileInput.addEventListener("change", () => {
  if (fileInput.files[0]) void uploadFile(fileInput.files[0]);
  fileInput.value = "";
});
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
    void uploadFile(files[0]);
  }
});
retryBrief.addEventListener("click", () => void loadBrief());
modelSelect.addEventListener("change", () => {
  clearAnswer();
  void loadBrief();
});
for (const button of languageButtons) {
  button.addEventListener("click", () => {
    if (button.dataset.language !== state.language) void loadBrief(button.dataset.language);
  });
}
void loadModelOptions();

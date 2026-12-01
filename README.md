# NyayaBrief

NyayaBrief turns an Indian judgment into a five-part study brief with page-level evidence and a citation ledger. One Rust process serves the page and API.

## Run locally

Install or update stable Rust to 1.92 or newer. [Rust installation](https://rustup.rs/)

In the project directory, create `.env` if you don't already have it.

```zsh
cp -n .env.example .env
```

On Windows PowerShell, use `if (-not (Test-Path .env)) { Copy-Item .env.example .env }`. Windows builds also need the MSVC linker from the Visual Studio C++ Build Tools: `winget install Microsoft.VisualStudio.2022.BuildTools` with the "Desktop development with C++" workload.

In VS Code, open `.env` and fill in the keys you want to use. NyayaBrief reads the file on startup. Exported environment variables take precedence. [Get a Gemini API key](https://aistudio.google.com/apikey)

| Setting | What it does |
| --- | --- |
| `GEMINI_API_KEY` | Enables Gemini in the model picker. |
| `GEMINI_MODEL` | Overrides the Gemini default, `gemini-3.8-flash`. |
| `OPENAI_API_KEY` | Enables OpenAI in the model picker. |
| `OPENAI_MODEL` | Overrides the OpenAI default, `gpt-6-luna`. Choose a model that supports Structured Outputs in the Responses API. |

GPT-6 Luna uses low reasoning effort by default in NyayaBrief. OpenAI's standard rates are $0.10 per million uncached input tokens and $0.50 per million output tokens. A request with 20,000 input tokens and 1,000 output tokens costs about $0.0025 at those rates. [GPT-6 Luna pricing](https://developers.openai.com/api/docs/models/gpt-6-luna)

```zsh
cargo run
```

Open [http://127.0.0.1:3000](http://127.0.0.1:3000). Upload `fixtures/mini_judgment.txt` to try the app with a fictional judgment. Text extraction and the citation ledger work with both key fields blank. Restart the server after changing `.env`.

The **AI model** picker below the upload controls applies to summaries, follow-up questions, and citation suggestions. It starts on Gemini if configured and OpenAI if it is the only configured provider. Each request uses the selected model. Gemini retries HTTP 429, 500 and 503 on the same model after 2, 5 and 10 seconds. Switching models after an upload refreshes the brief for the selected language.

The tests use a synthetic judgment and local mocks for Gemini and OpenAI.

```sh
cargo test
```

## Evaluation

On Supreme Court judgments that were not used to build it ([R6 report](docs/evaluation/r6-evaluation.md), [R8 update](docs/evaluation/r8-coverage-and-summary-check.md)):

| Measure | Result |
| --- | --- |
| Precedents in the editors' "Case Law Reference" tables also found in the judgment body | 99.7% (set A); 94.7% on the untouched set B, 100% after the fixes it prompted |
| Table citations whose format the ledger reads (Indian, English, Commonwealth, US, High Court and journal reports) | 98.0% (set A), 100% (set B) |
| Ledger precision, 60 random entries labelled by hand | 83.3% strict, 88.3% with boundary errors counted correct; both error causes since fixed |
| Planted citations sorted correctly (real → verified, typo → needs review, fabricated, uncited landmark case, wrong section or Act year → invented) | 99.1% (339) and 98.0% (151) |
| Brief decisions matching the final order and headnote, 5 judgments checked by hand | 5 of 5 |
| Invented citations in those model-written briefs | 0 genuine, 1 false alarm (since fixed) |

Run the offline evaluation (no model calls) on any folder of judgment PDFs:

```sh
cargo run --release -- eval path/to/pdfs report.json
```

## Demo with a public judgment

A step-by-step script with expected results is in [docs/demo.md](docs/demo.md). In short:

1. Upload `fixtures/test-pdfs/scr-2023-10-1155-1173.pdf` and watch the ledger fill. Expand **Source** under an entry, and under a brief bullet.
2. In **Check a citation**, paste `Kesavananda Bharati v. State of Kerala, (1973) 4 SCC 225` (not in this judgment) and `2022 INSC 537` (needs review: the judgment cites `2022 INSC 573`).
3. Upload `fixtures/test-pdfs/2025-insc-1086-amit-nehra.pdf` and ask what the court ordered, which precedents it relied on, and what the mayor instructed the resolution professional (withheld: not in the judgment).
4. Press **Find more with AI** on `fixtures/test-pdfs/2024-insc-403-shriram-chits.pdf`, and switch a brief to हिन्दी.

Free-tier model quotas run out quickly. If a brief fails with a rate-limit message, choose a model with quota left in `.env` (`GEMINI_MODEL`) or pick OpenAI in the **AI model** menu.

Uploads accept PDF and UTF-8 text up to 20 MB. PDFs need selectable text. A PDF with fewer than 500 non-whitespace characters is treated as a likely scan. Upload a text export if you have one. Text uploads can use form feeds or `[[PAGE n]]` markers to preserve page breaks.

## How it works

| Step | What NyayaBrief does |
| --- | --- |
| Clean | Removes PDF furniture before anything reads the text: SCR margin letters (A–H), page numbers, running headers and footers, digital-signature blocks and double spacing. Wrapped lines are rejoined so a case name split across lines reads as one. |
| Extract | Reads the PDF page by page, finds supported case and statute formats with Rust regexes, and deduplicates by citation kind and normalized string. Covers SCC, SCR (including volume-less and `Suppl.`), AIR, SCC OnLine, JT, SCALE, MANU and neutral citations, case names, sections and articles, Acts cited by name, and the short forms each judgment defines ("the Act 1986", "NI Act", "the 2019 Act"). The ledger includes every detected occurrence, its page-local UTF-8 byte offsets and the surrounding text as evidence. |
| Summarise | Sends page-marked text and the extracted ledger to the configured model for a structured English or Hindi draft. Documents over 700,000 characters are split into windows of up to 40 pages before a merge call. All windows and the merge use the selected model. |
| Verify | Clears metadata absent from the first three pages and checks citations from the actual bullet text. Each citation is **verified** (it appears in the judgment), **needs review** (a near-identical case name or reporter citation appears, such as a misspelling or a one-digit difference; the closest source citation and its pages are shown), or **invented** (nothing like it appears). Statutes, Acts and articles are never "near": a different section, year or Act is invented. Statute and article checks require a matching number and law within 500 characters, or a mention the ledger already tied to that law through a defined short form. Invented citations stay visible. Verified citations link to Indian Kanoon search. |
| Find more | **Find more with AI** asks the model for citations the patterns missed (short case names, rules, notifications, sections without an Act name). Nothing it returns is trusted: a suggestion must resemble a citation and match a contiguous span of the judgment with its punctuation preserved. Each match carries the page and surrounding text as evidence. Suggestions already in the ledger are counted as duplicates, and the rest are listed as rejected (`POST /api/judgments/{id}/suggest`). |
| Check | **Check a citation** sends any pasted text through the same verifier, with no model call (`POST /api/judgments/{id}/check` with `{"text": "…"}`). Use it to test a citation, or to show that one the judgment never cites is rejected. |
| Retrieve | Uses Okapi BM25 to attach the closest source sentence to each bullet. Scores below 0.15 are labelled weak. Questions send only six retrieved passages; for questions about the outcome or the precedents relied on, up to three of them are the closing passages or passages that contain a cited case. The date and bench may come from the last two pages, where neutral-citation judgments put the signatures. NyayaBrief withholds answers marked unsupported by the model or containing invalid passage IDs or invented citations. |

The header shows unique ledger citations, and the unique citations in the brief that are verified, need review, or are invented. Answers are withheld if they contain a citation that is invented or only nearly matches. BM25 measures shared words, so Hindi prose against English source text can produce weak matches. Sessions live in memory until the server restarts.

### NLP course mapping

| IL-TUR task | NyayaBrief feature |
| --- | --- |
| SUMM (summarisation) | A structured, abstractive brief of the judgment. |
| RR (rhetorical roles) | Facts, issues, petitioner and respondent arguments, decision, and reasoning. |
| L-MT (legal machine translation) | A Hindi brief that keeps case names and citations in their source form. |

[IL-TUR benchmark paper](https://aclanthology.org/2024.acl-long.618/)

### Scope and privacy

NyayaBrief is for study purposes only. Verification checks recognized citation formats against the uploaded judgment. Read the cited passages and the original judgment to assess what the court held. Use public judgments only. Briefs and citation suggestions send extracted judgment text to the selected provider. Follow-up questions send the question and retrieved passages to that provider.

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
| `GEMINI_API_KEY` | Uses Gemini first for briefs and answers. Leave blank to use OpenAI directly if configured. |
| `GEMINI_MODEL` | Overrides the Gemini default, `gemini-3.8-flash`. |
| `GEMINI_FALLBACK_MODEL` | Gemini model to use when the main one stays overloaded (HTTP 429/500/503) after three retries at 2, 5 and 10 seconds. Defaults to `gemini-3.5-flash`. Set it to the same value as `GEMINI_MODEL` to disable. |
| `OPENAI_API_KEY` | Enables OpenAI when Gemini is unavailable, rate-limited, or returns an incomplete or invalid response after retries. |
| `OPENAI_MODEL` | Overrides the OpenAI default, `gpt-6-luna`. Choose a model that supports Structured Outputs in the Responses API. |

GPT-6 Luna uses low reasoning effort by default in NyayaBrief. OpenAI's standard rates are $0.10 per million uncached input tokens and $0.50 per million output tokens. A fallback request with 20,000 input tokens and 1,000 output tokens costs about $0.0025 at those rates. [GPT-6 Luna pricing](https://developers.openai.com/api/docs/models/gpt-6-luna)

```zsh
cargo run
```

Open [http://127.0.0.1:3000](http://127.0.0.1:3000). Upload `fixtures/mini_judgment.txt` to try the app with a fictional judgment. Text extraction and the citation ledger work with both key fields blank. Restart the server after changing `.env`.

The **AI model** picker below the upload controls applies to summaries and follow-up questions. **Auto** tries Gemini first and falls back to OpenAI when available. Selecting either provider directly uses only that provider. Switching models after an upload refreshes the brief for the selected language.

The tests use a synthetic judgment and local mocks for Gemini and OpenAI.

```sh
cargo test
```

## Demo with a public judgment

1. Use a text-based Supreme Court judgment. A document with 15–40 pages is a practical demo size. Try the 18-page judgment `2025 INSC 1086`. [Download the judgment](https://api.sci.gov.in/supremecourt/2025/12633/12633_2025_4_1501_64074_Judgement_09-Sep-2025.pdf)
2. Upload it and watch the ledger populate while the brief is being written. Look for `2022 SCC Online NCLAT 245` in the ledger and expand a source passage on a brief bullet.
3. Ask what the court ordered, then try a question about a mayor's instructions to the resolution professional. Compare the answer or withheld message with the retrieved passages.
4. Switch to हिन्दी and check that the citation strings retain their original form.

Uploads accept PDF and UTF-8 text up to 20 MB. PDFs need selectable text. A PDF with fewer than 500 non-whitespace characters is treated as a likely scan. Upload a text export if you have one. Text uploads can use form feeds or `[[PAGE n]]` markers to preserve page breaks.

## How it works

| Step | What NyayaBrief does |
| --- | --- |
| Clean | Removes PDF furniture before anything reads the text: SCR margin letters (A–H), page numbers, running headers and footers, digital-signature blocks and double spacing. Wrapped lines are rejoined so a case name split across lines reads as one. |
| Extract | Reads the PDF page by page, finds supported case and statute formats with Rust regexes, and deduplicates by citation kind and normalized string. Covers SCC, SCR (including volume-less and `Suppl.`), AIR, SCC OnLine, JT, SCALE, MANU and neutral citations, case names, sections and articles, Acts cited by name, and the short forms each judgment defines ("the Act 1986", "NI Act", "the 2019 Act"). The ledger includes every detected occurrence, its page-local UTF-8 byte offsets and the surrounding text as evidence. |
| Summarise | Sends page-marked text and the extracted ledger to the configured model for a structured English or Hindi draft. Documents over 700,000 characters are split into windows of up to 40 pages before a merge call. If generation switches to OpenAI, it also handles any remaining windows and the merge. |
| Verify | Clears metadata absent from the first three pages and checks citations from the actual bullet text. Each citation is **verified** (it appears in the judgment), **needs review** (a near-identical case name or reporter citation appears, such as a misspelling or a one-digit difference; the closest source citation and its pages are shown), or **invented** (nothing like it appears). Statutes, Acts and articles are never "near": a different section, year or Act is invented. Statute and article checks require a matching number and law within 500 characters, or a mention the ledger already tied to that law through a defined short form. Invented citations stay visible. Verified citations link to Indian Kanoon search. |
| Find more | **Find more with AI** asks the model for citations the patterns missed (short case names, rules, notifications, sections without an Act name). Nothing it returns is trusted: each suggestion is added only if its words are found in the judgment in order, allowing only spacing and punctuation to differ, and it carries the page and surrounding text as evidence. Suggestions already in the ledger are counted as duplicates, and the rest are listed as rejected (`POST /api/judgments/{id}/suggest`). |
| Check | **Check a citation** sends any pasted text through the same verifier, with no model call (`POST /api/judgments/{id}/check` with `{"text": "…"}`). Use it to test a citation, or to show that one the judgment never cites is rejected. |
| Retrieve | Uses Okapi BM25 to attach the closest source sentence to each bullet. Scores below 0.15 are labelled weak. Questions send only the top six retrieved passages. NyayaBrief withholds answers marked unsupported by the model or containing invalid passage IDs or invented citations. |

The header shows unique ledger citations, and the unique citations in the brief that are verified, need review, or are invented. Answers are withheld if they contain a citation that is invented or only nearly matches. BM25 measures shared words, so Hindi prose against English source text can produce weak matches. Sessions live in memory until the server restarts.

### NLP course mapping

| IL-TUR task | NyayaBrief feature |
| --- | --- |
| SUMM (summarisation) | A structured, abstractive brief of the judgment. |
| RR (rhetorical roles) | Facts, issues, petitioner and respondent arguments, decision, and reasoning. |
| L-MT (legal machine translation) | A Hindi brief that keeps case names and citations in their source form. |

[IL-TUR benchmark paper](https://aclanthology.org/2024.acl-long.618/)

### Scope and privacy

NyayaBrief is for study purposes only. Verification checks recognized citation formats against the uploaded judgment. Read the cited passages and the original judgment to assess what the court held. Use public judgments only. Brief generation sends extracted judgment text to the active provider. Follow-up questions send the question and retrieved passages. With fallback enabled, a failed request may send the same text to both Google and OpenAI.

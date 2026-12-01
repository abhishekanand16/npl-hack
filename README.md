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
cargo run --release
```

Open the local app and click **Try demo** to load a fictional judgment. Text extraction, the ledger, and the citation checker work with both key fields blank. Restart the server after changing `.env`. [Open NyayaBrief](http://127.0.0.1:3000)

**Generate brief** starts the first model request. Switching language or model loads a cached brief when one is available and lets you generate it otherwise. The **AI model** picker applies to briefs, follow-up questions, and citation suggestions. It starts on Gemini when configured. With both providers configured, choose **Auto** to try OpenAI once if Gemini is rate-limited or unavailable. Selecting Gemini or OpenAI keeps requests on that provider.

The tests use a synthetic judgment and local mocks for Gemini and OpenAI.

```sh
cargo test
```

## Demo with a public judgment

1. Use a text-based Supreme Court judgment. A document with 15–40 pages is a practical demo size. Try the 18-page judgment `2025 INSC 1086`. [Download the judgment](https://api.sci.gov.in/supremecourt/2025/12633/12633_2025_4_1501_64074_Judgement_09-Sep-2025.pdf)
2. Upload the PDF and open **Citations**. Search for `2022 SCC Online NCLAT 245`, open the source passage, and use **Open PDF page** to inspect the original.
3. Click **Generate brief**. Open a source link from a bullet, then try **Brief audit** under **Citations** to filter the verification results.
4. Use **Final order** in **Ask** and compare the answer with its supporting passages. Switch to हिन्दी, generate the Hindi brief, and check that the citations and page links carry over.

Uploads accept PDF and UTF-8 text up to 20 MB. PDFs need selectable text. A PDF with fewer than 500 non-whitespace characters is treated as a likely scan. Upload a text export if you have one. Text uploads can use form feeds or `[[PAGE n]]` markers to preserve page breaks.

## How it works

| Step | What NyayaBrief does |
| --- | --- |
| Clean | Removes PDF furniture before anything reads the text: SCR margin letters (A–H), page numbers, running headers and footers, digital-signature blocks and double spacing. Wrapped lines are rejoined so a case name split across lines reads as one. |
| Extract | Reads the PDF page by page, finds supported case and statute formats with Rust regexes, and deduplicates by citation kind and normalized string. Covers SCC, SCR (including volume-less and `Suppl.`), AIR, SCC OnLine, JT, SCALE, MANU and neutral citations, case names, sections and articles, Acts cited by name, and the short forms each judgment defines ("the Act 1986", "NI Act", "the 2019 Act"). The ledger includes every detected occurrence, its page-local UTF-8 byte offsets and the surrounding text as evidence. |
| Summarise | Sends page-marked text and the citation ledger for an English draft. Documents over 700,000 characters are split into windows of up to 40 pages before a merge call. Hindi generation translates the checked English bullets and keeps their citation strings and source passages. |
| Verify | Checks each citation in the bullet text and labels it **Verified**, **Needs review**, or **Absent from source**. The audit links to exact occurrences and shows the closest source passage for near matches. Statutes, Acts and articles require an exact match. The title and court come from the first three pages. The date and bench can also come from the last two pages. |
| Find more | **Find more with AI** proposes citations the patterns missed. Each accepted suggestion must match a contiguous source span with the original punctuation. Accepted entries join the session ledger and become available in the checker and exact citation lookups. |
| Retrieve | Uses Okapi BM25 to attach source passages to bullets. Questions about orders and precedents prioritise the closing directions and judicial discussion of cited cases. Exact citation lookups return the source passage locally. Other questions send up to six excerpts to the model and require supporting passage IDs. Answers with absent or near-match citations are withheld. |

Identical uploads reuse the parsed judgment and completed briefs while cached. Concurrent brief requests for the same document, model and language share one generation job. The cache is bounded and expires after 30 minutes of inactivity. The source reader highlights cleaned-text spans using page-local UTF-8 offsets.

### Evaluation

```zsh
cargo run --release -- --benchmark 12
cargo run --release -- --benchmark-retrieval
```

The first command reports p50 and p95 server-side processing times for all 10 bundled PDFs, including repeat uploads. The second checks the top six passages for 24 labelled answerable questions. Set `NYAYABRIEF_PROFILE=1` to print stage timings and details on retrieval misses.

In a 12-run release benchmark on the development Mac, p95 ledger processing was 57–255 ms for the 15–40 page fixtures and under 5 ms for repeat uploads across all 10 PDFs. These timings exclude HTTP upload and browser rendering. The top six passages contained all labelled evidence for 24 of 24 answerable questions.

With working provider credentials, `--benchmark-negatives` evaluates withholding on six unsupported questions and `--benchmark-models 3` compares full and compact summary inputs. These commands make live API calls. Full context remains the default while the compact prompts are evaluated.

### NLP course mapping

| IL-TUR task | NyayaBrief feature |
| --- | --- |
| SUMM (summarisation) | A structured, abstractive brief of the judgment. |
| RR (rhetorical roles) | Facts, issues, petitioner and respondent arguments, decision, and reasoning. |
| L-MT (legal machine translation) | A Hindi brief that keeps case names and citations in their source form. |

[IL-TUR benchmark paper](https://aclanthology.org/2024.acl-long.618/)

### Scope and privacy

NyayaBrief is for study purposes only. Use public judgments and read the cited passages in the original judgment to assess what the court held. English briefs and citation suggestions send extracted judgment text to the selected provider. Hindi translation sends the checked English brief. Follow-up questions send the question and retrieved passages. Auto can send the same material to OpenAI after Gemini is unavailable.

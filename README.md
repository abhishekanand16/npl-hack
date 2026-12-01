# NyayaBrief

NyayaBrief turns an Indian judgment into a five-part study brief with page-level evidence and a citation ledger. One Rust process serves the page and API.

## Run locally

Install or update stable Rust to 1.92 or newer. [Rust installation](https://rustup.rs/)

[Get a Gemini API key](https://aistudio.google.com/apikey). The server reads `GEMINI_API_KEY` (and optionally `GEMINI_MODEL`) from the environment, or from a `.env` file in the project directory. Variables already exported in the shell take precedence over `.env`. `.env` is git-ignored.

**Option A: `.env` file (any OS)**

```sh
cp .env.example .env    # Windows PowerShell: Copy-Item .env.example .env
# edit .env and set GEMINI_API_KEY='...'
cargo run
```

**Option B: macOS / Linux (zsh), key typed at a hidden prompt**

```zsh
read -rs 'GEMINI_API_KEY?Gemini API key: '
printf '\n'
export GEMINI_API_KEY
cargo run
```

**Option C: Windows PowerShell, key typed at a hidden prompt**

```powershell
$env:GEMINI_API_KEY = [Net.NetworkCredential]::new('', (Read-Host 'Gemini API key' -AsSecureString)).Password
cargo run
```

Windows builds need the MSVC linker from the Visual Studio C++ Build Tools (`winget install Microsoft.VisualStudio.2022.BuildTools` with the "Desktop development with C++" workload).

Open [http://127.0.0.1:3000](http://127.0.0.1:3000). Upload `fixtures/mini_judgment.txt` to try the app with a fictional judgment. Text extraction and the ledger also work without a key. Set `GEMINI_API_KEY` to enable brief and answer generation. Set `GEMINI_MODEL` to override `gemini-3.8-flash`. If the model is still overloaded (HTTP 429/503) after three retries with backoff, NyayaBrief switches to `GEMINI_FALLBACK_MODEL` (default `gemini-3.5-flash`).

Run the tests separately. They use a synthetic judgment and a local mock of Gemini, so they require no Gemini key or quota.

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
| Extract | Reads the PDF page by page, finds supported case and statute formats with Rust regexes, and deduplicates by citation kind and normalized string. The ledger includes every detected occurrence and its page-local UTF-8 byte offsets. |
| Summarise | Sends page-marked text and the extracted ledger to Gemini for a structured English or Hindi draft. Documents over 700,000 characters are split into windows of up to 40 pages before a merge call. |
| Verify | Clears metadata absent from the first three pages and checks citations from the actual bullet text. Statute and article checks require a matching number and law within 500 characters. Invented citations stay visible. Verified citations link to Indian Kanoon search. |
| Retrieve | Uses Okapi BM25 to attach the closest source sentence to each bullet. Scores below 0.15 are labelled weak. Questions send only the top six retrieved passages. NyayaBrief withholds answers marked unsupported by Gemini or containing invalid passage IDs or invented citations. |

The header shows unique ledger citations, unique source-verified citations used in the brief, and unique invented citations. BM25 measures shared words, so Hindi prose against English source text can produce weak matches. Sessions live in memory until the server restarts.

### NLP course mapping

| IL-TUR task | NyayaBrief feature |
| --- | --- |
| SUMM (summarisation) | A structured, abstractive brief of the judgment. |
| RR (rhetorical roles) | Facts, issues, petitioner and respondent arguments, decision, and reasoning. |
| L-MT (legal machine translation) | A Hindi brief that keeps case names and citations in their source form. |

[IL-TUR benchmark paper](https://aclanthology.org/2024.acl-long.618/)

### Scope and privacy

NyayaBrief is for study purposes only. Verification checks recognized citation formats against the uploaded judgment. Read the cited passages and the original judgment to assess what the court held. Use public judgments only. Brief generation sends extracted judgment text to Google, and follow-up questions send the question and retrieved passages.

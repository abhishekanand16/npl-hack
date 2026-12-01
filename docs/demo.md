# NyayaBrief demo script (about 6 minutes)

**The point to land:** an LLM writes the brief, but every case, statute and section it mentions is checked against the uploaded judgment by deterministic code, with the page and source text as evidence. Anything the judgment does not contain is shown as invented, never hidden.

## Before the demo

1. Fill `.env` (see the README). Free-tier Gemini keys have a small daily quota: if briefs fail with a rate-limit message, set `GEMINI_MODEL` to a model with quota left (for example `gemini-2.5-flash`) or pick **OpenAI** in the **AI model** menu. Auto uses Gemini when a Gemini key is set, and does not switch providers by itself.
2. `cargo run --release` and open <http://127.0.0.1:3000>.
3. Keep these fixtures at hand (`fixtures/test-pdfs/`):
   - `scr-2023-10-1155-1173.pdf`: *Universal Sompo v. Suresh Chand Jain*, 19 pages (main demo)
   - `2025-insc-1086-amit-nehra.pdf`: *Amit Nehra v. Pawan Kumar Garg*, 18 pages (Q&A)
   - `2024-insc-403-shriram-chits.pdf`: *Shriram Chits v. Raghachand Associates*, 14 pages (Find more with AI)
4. Upload each judgment once beforehand to warm up, so the live run is not the first model call of the day.

## 1. Upload and ledger (1 min): *Universal Sompo*

- Drop `scr-2023-10-1155-1173.pdf`. The **citation ledger** fills in seconds, with no AI involved: about 50 citations, including case names, SCC/SCR/AIR and neutral citations, sections, articles and Acts.
- Expand **Source** under any entry to show the sentence it came from, with its page.
- Point out the short-form resolution: `Section 23 of the Act 1986` is tied to the *Consumer Protection Act, 1986*, because the judgment defines "the Act 1986".

## 2. The brief (1.5 min)

- The five sections: facts, issues, arguments by side, decision, reasoning. Title, date and bench are accepted only if they appear verbatim in the judgment.
- Green citations in the brief were verified against the source and link to an Indian Kanoon search.
- Open **Source · p.** under a bullet to show the passage that supports it.
- Header counts: source citations, verified in brief, needs review, invented.

## 3. Catching invented citations (1.5 min), the core feature

In **Check a citation**, paste each line in turn (no AI call; this is the same check every brief bullet goes through):

| Paste | Result | Why |
| --- | --- | --- |
| `Ibrat Faizan v. Omaxe Buildhome Private Limited` | Verified, pp. 3, 12, with the source sentence | It is in the judgment |
| `Kesavananda Bharati v. State of Kerala, (1973) 4 SCC 225` | Not in this judgment | A famous case this judgment never cites: exactly what an LLM might invent |
| `2022 INSC 537` | Needs review, closest `2022 INSC 573` (pp. 3, 12) | Two digits swapped: shown as a near miss with the real one |
| `Section 23 of the Consumer Protection Act, 1987` | Not in this judgment | Wrong year: statutes are never "close enough" |

Line to say: *"Finding a citation in the judgment proves the judgment contains it, not that the court applied it correctly. We say so on the page."*

## 4. Find more with AI (45 s): *Shriram Chits*

- Upload `2024-insc-403-shriram-chits.pdf` and press **Find more with AI**.
- The model suggests citations the patterns missed (short case names such as *Laxmi Engineering Works*, sections cited without an Act). Each suggestion is added only if its words are found in the judgment. The status line counts what was added, what was already in the ledger, and what was rejected, and the rejected suggestions are listed.

## 5. Questions (1 min): *Amit Nehra*

- *What did the court finally order?* The answer cites the closing passage: appeal allowed, reliefs granted, no order as to costs.
- *Which precedents did the court rely on?* Answer: *Puneet Kaur v. K.V. Developers Pvt. Ltd.*, 2022 SCC Online NCLAT 245.
- *What did the mayor instruct the resolution professional?* **Not stated in this judgment.** Answers are withheld when the passages do not support them, or when they contain a citation that is invented or only nearly matches.
- Switch the brief to **हिन्दी**: case names and citations stay in their original form, and are verified the same way.

## 6. Results (30 s)

From [docs/evaluation/r6-evaluation.md](evaluation/r6-evaluation.md), on Supreme Court judgments not used to build the system:

- **Body recall:** 99.7% / 94.7% of the editors' "Case Law Reference" precedents are found in the judgment body.
- **Planted citations:** 99.1% / 98.0% sorted correctly. That means 100% of real citations verified, 100% of uncited landmark cases and wrong Act years flagged, and fabricated reporters 97.5–100% flagged.
- **Precision:** 83.3% strict on 60 hand-labelled ledger entries; both causes of error found were then fixed.

## If asked

- **"Did you train a model?"** No. The starter datasets are used to evaluate. The NLP is the extraction (legal citation recognition, coreference of "the Act 1986" to its full name), cleaning, BM25 retrieval, fuzzy matching and the verification, which check whatever the LLM writes.
- **Scanned PDFs?** Rejected with a message; there is no OCR.
- **Known limits:** a citation split across a page break; foreign and High Court reporter formats; the verifier checks that a citation is in the judgment, not that it is good law.

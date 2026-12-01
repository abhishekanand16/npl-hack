# R1 baseline: NyayaBrief on 10 Supreme Court judgments

Measured on `main` at `be548ef` (after R0), 1 December 2026, Windows, free-tier Gemini key, no OpenAI key.
This is a measurement of the existing app only; fixes land in R2–R5.

## Test set

`fixtures/test-pdfs/` now holds 10 public Supreme Court judgments:

| Files | Format | Pages | Source |
| --- | --- | --- | --- |
| `2024-insc-*`, `2025-insc-*` (5) | Neutral-citation (INSC) judgments as issued | 14–148 | sci.gov.in |
| `scr-*` (5) | Supreme Court Reports (SCR) volumes with headnotes and a "Case Law Reference" table | 16–107 | AWS Open Data registry, `indian-supreme-court-judgments` bucket (`data/pdf/year=YYYY/english/`) |

The SCR "Case Law Reference" table lists every precedent the editors found in the judgment, which gives a ground truth for reporter citations.

## Citation ledger (no LLM)

| Judgment | Pages | Ledger entries | SCR table recall |
| --- | --- | --- | --- |
| 2024-insc-403-shriram-chits | 14 | 17 | – |
| 2024-insc-753-sukanya-shantha | 148 | 127 | – |
| 2025-insc-1086-amit-nehra | 18 | 9 | – |
| 2025-insc-1330-madras-bar-association | 137 | 74 | – |
| 2025-insc-831-dhanasingh-prabhu | 57 | 41 | – |
| scr-2023-10-101-116 | 16 | 25 | 3/4 |
| scr-2023-10-1049-1082 | 34 | 106 | 18/20 |
| scr-2023-10-1091-1132 | 42 | 85 | 12/18 |
| scr-2023-10-1155-1173 | 19 | 49 | 4/5 |
| scr-2024-3-187-293 | 107 | 67 | no table |
| **SCR reporter recall** | | | **37/47 (79%)** |

Every page was read; upload plus ledger took 1.4–13.5 s.

**Missed by pattern (from the SCR tables and hand-labelling the two shortest INSC judgments):**

- SCR citations without a volume or in a supplementary volume: `[1964] SCR 203`, `[1994] 5 Suppl. SCR 465`, `[1966] Suppl. SCR 230` (10 of the 10 SCR misses).
- Acts cited without a section: `Chit Funds Act 1982`, `Consumer Protection Act, 1986`, `Companies Act, 1956`.
- Sections of Acts named without a year: `Section 28 and Section 29 of the Chit Fund Act`, `Section 101 and 102 of the Evidence Act`.
- Back-references to a defined short form: `Section 2(1)(d) of the Act of 1986`, `Section 23 of the Act 1986`.
- Case names more than 200 characters from a reporter citation after page 2: `… v. Puma Realtors Pvt. Ltd.`, `Lilavathi v. Kiritlal (supra)`.
- Case names cut at line breaks or abbreviations: `Leelavathi Kirtilal Medical Trust v. Unique Shanti` (should end `Developers`), `Abdulla Kabir v. Md`, `State of Jammu & Kashmir vs. R. K`.

**Extraction noise:** SCR pages start with A–H margin letters and a page number and repeat running headers (`SUPREME COURT REPORTS`, `[2023] 10 S.C.R.`, the case title); INSC pages repeat `C. A. No. 4296 of 2025 Page 5 of 18`, put a blank line after every line, contain runs of spaces and a digital-signature block. Hyphenated words use en dashes (`predecessors–in–interest`).

## Live brief, Q&A and Hindi (Gemini)

`gemini-3.8-flash` returned HTTP 429 on most requests; the R0 retry and fallback to `gemini-3.5-flash` served them.

| Judgment | Time | Bullets | Ledger cites used | Flagged invented |
| --- | --- | --- | --- | --- |
| amit-nehra (18 pp) | 25 s | 17 | 2 of 9 | 0 |
| shriram-chits (14 pp) | 25 s | 19 | 0 of 17 | 0 |
| scr-2023-10-1155-1173 (19 pp) | 56 s | 13 | 4 of 49 | **2 (both false alarms)** |
| scr-2024-3-187-293 (107 pp) | 51 s | 24 | 7 of 67 | 0 |

All five sections were filled except `arguments` for the 19-page SCR judgment. Every bullet had a source passage scored "strong".

**Problems found**

1. **False "invented" flags.** Both flags on the 19-page judgment are real citations:
   - `Section 23 of the Consumer Protection Act, 1986`: the judgment writes `Section 23 of the Act 1986` after defining `'the Act 1986'`; the verifier does not resolve defined short forms.
   - `Ibrat Faizan v. Omaxe Buildhome Private Limited`: the bullet starts "Relying on Ibrat Faizan v. …"; the party pattern absorbs "Relying on", so the key no longer matches the source.
2. **Citation placeholders in bullets.** Bullets contain `[7]`, `[10]`, `[11]` (ledger ids) despite the instruction not to add placeholders.
3. **Briefs rarely cite precedents.** 0–7 ledger citations are used per brief, even where the reasoning rests on them (shriram-chits relies on four SCC cases; none appear).
4. **Metadata gaps.** INSC briefs have no date or bench (the date and judges' names are at the end of the judgment, but metadata is only accepted from the first three pages), and the case title includes `…APPELLANT(S)` role labels.

**Q&A on amit-nehra**

| Question | Result |
| --- | --- |
| What did the court finally order? | Answered "no order as to costs": a fragment of the order, not the outcome (appeal allowed, claim to be considered) |
| What did the mayor instruct the resolution professional? | Withheld, as designed (unsupported) |
| Which sections of the IBC were discussed? | Failed after 137 s: primary and fallback model both rate-limited |
| Which precedents did the court rely on? | Withheld, although the court relied on *Puneet Kaur v. K.V. Developers* |

Retrieval sends six BM25 passages; questions about the outcome or the precedents relied on do not share enough words with the passages that answer them.

**Hindi brief:** worked in 27 s; case names, project names and dates stayed in their source form; 3 ledger citations used, 0 flagged.

## Plan

| Stage | Addresses |
| --- | --- |
| R2 text cleanup | Extraction noise; party names cut at line breaks |
| R3 extraction recall | SCR volume-less and Suppl. citations, Acts without sections, Acts without years, defined short forms, distant case names |
| R4 verification | False invented flags, placeholders in bullets, a "needs review" state, evidence per citation in the UI |
| R5 LLM-suggested citations | Citations the patterns still miss, admitted only after deterministic verification |
| Later | Q&A retrieval for outcome and precedent questions; metadata from the end of INSC judgments |

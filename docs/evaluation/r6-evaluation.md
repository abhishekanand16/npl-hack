# R6 evaluation: NyayaBrief on held-out Supreme Court judgments

Measured 1 December 2026 on `stage/r6-evaluation`. Everything except the end-to-end briefs runs offline with no model calls:

```sh
cargo run --release -- eval <folder of judgment PDFs> [report.json]
```

## Data

Supreme Court Reports PDFs from the AWS Open Data registry (`indian-supreme-court-judgments` bucket, `data/pdf/year=YYYY/english/`), picked at random by year and size. None of them were used while building R1–R5.

| Set | Judgments | Pages | Use |
| --- | --- | --- | --- |
| A, held out | 20 (2019, 2021, 2022, 2024, 2025) | 869 | Measured, then used to find three citation formats the ledger missed |
| B, final | 9 readable of 10 (2018, 2020, 2023) | 257 | Measured once, before any fix it prompted |

One set-B PDF (`2018_10_974_1004`) is a scan and is rejected at upload, as designed.

## 1. Citation extraction: recall against the editors' tables

Each SCR judgment carries a "Case Law Reference" (or, from 2024, "Case Law Cited") table listing the precedents the editors found. Two measures:

- **Format coverage**: of the citation-like strings in the table (counted by an independent loose pattern), how many the ledger's patterns parse.
- **Body recall**: of the table's precedents whose citation also appears in the judgment outside the table, how many the ledger finds there, with the table blanked out. A precedent counts as found under any of its parallel citations (`2017 INSC 1068 : [2017] 13 SCR 100 : (2017) 16 SCC 680`). Cross-references to pages of the same judgment are excluded.

| Set | Tables | Format coverage | Body recall |
| --- | --- | --- | --- |
| A (after its fixes) | 19 | 473/495 = **95.6%** | 313/314 = **99.7%** |
| B (first and only measurement) | 6 | 38/39 = **97.4%** | 36/38 = **94.7%** |

- **Unparsed formats** are out of scope for Indian Supreme Court patterns: English and Commonwealth reports (`[1999] UKHL 1`, `[2002] 2 AC 357`, `(1994) 181 CLR 41`), US reports, High Court reporters (`(1996) 2 ALT 526`, `(1901) 25 Bom 287`) and journal articles.
- **Formats added because of set A:** volume in brackets (`[2012] (13) SCR 402`), the Digital SCR order `[1963] Supp. 1 SCR 242`, and supplementary SCC volumes (`(1991) Supp. 1 SCC 600`).
- **Set B misses:** `2003 (6) Suppl. SCR 541` (an unbracketed year; now handled, so set B would read 37/38), and `[2015] 15 SCR 287` split across a page break (`[2015]` ends page 16). Citations split across pages are a known limitation because pages are scanned separately.
- Eight table precedents in set A appear only in the table: the body names the case without a citation, so no string-based extractor can find them there. They are excluded from body recall.

## 2. Citation extraction: precision

60 ledger entries sampled at random from set A (fixed seed) and labelled by hand, before the header fix below:

| Label | Count |
| --- | --- |
| Correct citation, correct boundaries | 50 |
| Correct citation, boundaries off (a party alias after `@` dropped: `GUDDU RAI v. STATE OF BIHAR` for `DHANANJAY RAI @ GUDDU RAI v. …`) | 3 |
| Not a citation | 7 |

**Precision: 83.3% strict, 88.3% counting boundary errors as correct.**

All 7 wrong entries had two causes, both fixed in this stage:
- **6 were Digital SCR page headers** (`[2024] 11 S.C.R. 2283`, `[2025] 8 S.C.R. 17` read from `S.C.R. 17.08.2022`). The header line carries a page number, so the cleanup did not see it repeat. `clean.rs` now recognises the volume header with the page number before or after it, which removed 289 header-derived entries from set A's ledger (2,172 to 1,883) with recall unchanged.
- **1 was a bench line** (`VIKRAM NATH AND B. V. NAGARATHNA`, the initial `V.` read as "v."). A "v." right after a bare initial is now ignored.

The sample was not re-drawn after the fixes, so 83.3% / 88.3% is the honest measured figure.

## 3. Verifier: planted citations

For each judgment, citations are planted into a sentence and run through the same verifier as brief bullets and answers:

- **Real citations** taken from the judgment's own ledger are expected to be verified.
- **One-digit typos** of a real reporter citation are expected to need review.
- **Fabricated SCC citations**, **landmark cases the judgment never mentions** (Kesavananda Bharati, Maneka Gandhi, Vishaka, …), **a real section number plus 13** and **a real Act with the year plus one** are expected to be invented.

| Planted | Set A n | Expected outcome, A | Set B n | Expected outcome, B |
| --- | --- | --- | --- | --- |
| Real citation → verified | 151 | **100%** | 67 | **100%** |
| One-digit reporter typo → needs review | 39 | **100%** | 17 | **94.1%** (1 invented) |
| Fabricated reporter → invented | 40 | **97.5%** (1 needs review) | 18 | **100%** |
| Landmark case not cited → invented | 36 | **100%** | 16 | **100%** |
| Real Act, wrong year → invented | 35 | **100%** | 17 | **100%** |
| Real section, wrong number → invented | 38 | **94.7%** (2 verified) | 16 | **87.5%** (2 verified) |
| **All** | 339 | **99.1%** | 151 | **98.0%** |

No planted citation went unrecognised. Every deviation was checked by hand:
- **Wrong section "verified" (4 cases):** the shifted number turned out to be cited too (`Section 50 of the 1996 Act`, `Section 114 of the Evidence Act`, `Section 19(3)` and `Section 16` of the FTDR Act), so verifying them is correct.
- **Fabricated `(1990) 9 SCC 452`:** sent to review because the judgment cites a near-identical `(1990) 9 SCC 4xx`.
- **Typo `(1975) 1 SCC 200`:** marked invented because the real citation is `(1975) 1 SCC 199`, so three characters differ, which is below the review threshold.

## 4. End to end: model-written briefs (set B)

Three briefs on set-B judgments: one with `gemini-2.5-flash`, two with `gpt-6-luna` once the free Gemini quota ran out.

| Judgment | Model | Time | Bullets | Source citations used | Flagged |
| --- | --- | --- | --- | --- | --- |
| 2018_2_1015_1044 | gemini-2.5-flash | 28 s | 28 | 2 | 0 |
| 2020_13_1044_1073 | gpt-6-luna | 9 s | 19 | 4 | 0 |
| 2018_13_47_90 | gpt-6-luna | 10 s | 19 | 7 | 1 |

The one flag was a false alarm: `CPC and the Provincial Small Cause Courts Act, 1887`, where the Act name absorbed "CPC and the". Act names now drop a leading code abbreviation joined by "and". No genuinely invented citation appeared in these three briefs. That is a small sample: the planted-citation results above are the measure of what the verifier catches.

OpenAI usage for this stage: two briefs and one probe, about $0.01.

## Not done

- **IL-TUR / InLegalNER (legal NER) benchmark.** The datasets on Hugging Face (`Exploration-Lab/IL-TUR`, `opennyaiorg/InLegalNER`) require a signed-in account to accept their terms. With the files in hand, the same `eval` approach gives entity-level precision and recall for PRECEDENT, STATUTE and PROVISION.
- **Summary quality** (facts / issues / decision correctness) is not scored automatically.

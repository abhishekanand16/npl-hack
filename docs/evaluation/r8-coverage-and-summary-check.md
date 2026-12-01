# R8: wider citation coverage and a summary-quality check

Measured 1 December 2026 on `stage/r8-coverage`, with the R6 data (sets A and B, see [r6-evaluation.md](r6-evaluation.md)).

## Changes

- **Foreign, High Court and journal reports are recognised as citations**, so the verifier also checks them in briefs and answers. Before this, an invented English or High Court citation would have shown as plain text, neither verified nor flagged. Patterns cover:
  - UK and Commonwealth neutral citations: `[1999] UKHL 1`, `[2007] EWCA Civ 1148`, `[2020] UKSC 48`.
  - English and Australian law reports: `[2002] 2 AC 357`, `(1960) 2 Q.B. 187`, `[2001] 1 WLR 700`, `[1968] 1 All ER 20`, `(1852) 3 HLC 759`, `(1994) 181 CLR 41`, `Lloyd's Rep`.
  - US reports: `482 US 483`, `173 F.3d 933`, `995 F.Supp. 190`.
  - Indian Law Reports and older High Court reports: `ILR 37 Bom 415`, `(1901) 25 Bom 287`.
  - Indian journals: `(1996) 2 ALT 526`, `(2009) 3 ALD 385`, `(2016) 234 DLT 30`, `1987 Cri LJ 1845`, `(1961) 1 LLJ 339`.
  - `(2004) SCC OnLine Pat 1189`.

  The patterns are case-sensitive so that "AC" or "US" in ordinary prose is not read as a report.
- **Citations split by a page break are found.** For example, `[2015]` at the end of a page and `15 SCR 287` at the start of the next. The 120 characters either side of each page break are scanned together; a citation that crosses the break is recorded on the page where it starts, with the joined text as evidence.

## Extraction, re-measured (no model calls)

| | R6 | R8 |
| --- | --- | --- |
| Set A: table citations the ledger can parse | 95.6% | **98.0%** (485/495) |
| Set A: body recall | 99.7% | 99.7% (326/327) |
| Set B: table citations the ledger can parse | 97.4% | **100%** (39/39) |
| Set B: body recall | 94.7% | **100%** (39/39) |
| Planted citations sorted correctly (A / B) | 99.1% / 98.0% | 99.1% / 98.0% (unchanged) |

Set B's R8 figures come after fixes that its own misses prompted (the page break and `2003 (6) Suppl. SCR 541`), so they are no longer a clean held-out measurement. R6's 94.7% remains the untouched figure.

The new patterns added 151 ledger entries across both sets. All were reviewed by hand and all are real citations, for example `[1980] 3 All ER 161`, `297 US 1`, `[2008] EWCA Civ 1283`, `(1978) 1 Lloyd's Rep 225`, `ILR 31 Bom 314` and `(2010) 1 Bom CR 588`. The 10 table strings still unparsed in set A are journal articles and book citations, such as `(2007) 24(3) Journal of International Arbitration`.

## Summary quality: five briefs checked by hand

Five set-B judgments were summarised: one with `gemini-2.5-flash`, four with `gpt-6-luna`. Each brief's decision was compared with the judgment's final order and with the editors' "HELD" headnote, and its issues and reasoning were compared with the headnote.

| Judgment | Brief's decision | Final order and headnote | Correct |
| --- | --- | --- | --- |
| NHAI v. Progressive-MVR (JV), 2018 | Appeals allowed; tribunal awards on bitumen price adjustment set aside; base rate applies; issue estoppel only where matters are final | Same; headnote 1.1 on the base rate | Yes |
| Samir Agrawal v. CCI, 2020 | Appeal disposed of; any person may inform the CCI; findings that Ola and Uber did not breach s.3 left undisturbed | Same | Yes |
| Om Prakash Agarwal v. Vishan Dayal Rajpoot, 2018 | Appeals allowed; High Court judgment of 07.12.2016 set aside; parties bear own costs | Same, word for word | Yes |
| Union of India v. Agricas LLP, 2020 | Notifications and trade notices upheld; writ petitions dismissed; imports under interim orders dealt with under the Customs Act | Same; headnote: intra vires under s.3(2) | Yes |
| Krishnaveni Rai v. Pankaj Rai, 2020 | Appeal allowed; maintenance application remitted; ₹20,000 a month and ₹1,00,000 arrears within four weeks | Same, including the amounts | Yes |

**Decision correct in 5 of 5.** Issues and reasoning matched the headnotes' holdings in all five. Two of the briefs did not repeat minor costs directions in the decision section. None of the five briefs contained a genuinely invented citation. This is a hand check of five judgments, not an automatic score.

OpenAI usage for this stage: two briefs, under $0.01.

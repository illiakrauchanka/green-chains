// Search box and reviewer picker for the My PRs and NYA tabs. Pure
// functions, so node --test can check them (tests/ui/pr_filter.test.js).
//
// My PRs: the picker lists the reviewers the PRs still wait on (waiting_on),
// and picking one keeps only the PRs waiting on that person.
// NYA: the picker lists the authors who wait on your review.
"use strict";

// The names the picker offers for a list, sorted, each once.
function prPickNames(prs, review) {
  const seen = new Map();
  for (const p of prs) {
    const names = review ? (p.author ? [p.author] : []) : p.waiting_on || [];
    for (const n of names) {
      const k = n.toLowerCase();
      if (!seen.has(k)) seen.set(k, n);
    }
  }
  return [...seen.values()].sort((a, b) => a.localeCompare(b, undefined, { sensitivity: "base" }));
}

// Everything the search box looks at for one PR, lower case.
function prHaystack(p) {
  return [
    p.title, p.repo, `#${p.number}`, `${p.repo}#${p.number}`, p.author,
    ...(p.waiting_on || []), ...(p.approved_by || []), ...(p.changes_by || []),
  ].filter(Boolean).join(" ").toLowerCase();
}

// Keeps the PRs that match both the search text and the picked name.
// Every word of the search has to appear somewhere (title, repo, number,
// author or a reviewer). An empty search or no pick keeps everything.
function filterPrs(prs, query, who, review) {
  const words = String(query || "").toLowerCase().split(/\s+/).filter(Boolean);
  const pick = who ? who.toLowerCase() : "";
  return prs.filter((p) => {
    if (pick) {
      const names = review ? (p.author ? [p.author] : []) : p.waiting_on || [];
      if (!names.some((n) => n.toLowerCase() === pick)) return false;
    }
    if (!words.length) return true;
    const hay = prHaystack(p);
    return words.every((w) => hay.includes(w));
  });
}

if (typeof module !== "undefined") module.exports = { prPickNames, filterPrs };

// Checks the search box and reviewer picker of the My PRs and NYA tabs
// (app/ui/pr_filter.js). Run: node --test tests/ui/
"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const { prPickNames, filterPrs } = require("../../app/ui/pr_filter.js");

const pr = (number, repo, title, extra) => Object.assign({
  number, repo, title, approved_by: [], changes_by: [], waiting_on: [],
}, extra);

const mine = [
  pr(118, "acme/infra", "Rotate RDS certs", { waiting_on: ["dana", "team platform"] }),
  pr(131, "acme/infra", "Raise HPA max replicas", { waiting_on: ["Alex"], changes_by: ["olga"] }),
  pr(57, "acme/observability", "Alert on vLLM queue depth", { waiting_on: ["alex"], approved_by: ["olga"] }),
  pr(12, "acme/airflow-dags", "Retry policy for MLflow sync"),
];

const review = [
  pr(204, "acme/infra", "Move Karpenter", { author: "dana", waiting_on: ["you"] }),
  pr(88, "acme/airflow-dags", "Daily backfill", { author: "max", waiting_on: ["you"] }),
  pr(19, "acme/observability", "GPU dashboards", { author: "dana", waiting_on: ["you"] }),
];

const nums = (list) => list.map((p) => p.number);

test("picker lists each reviewer once, sorted, ignoring case", () => {
  assert.deepEqual(prPickNames(mine, false), ["Alex", "dana", "team platform"]);
});

test("picker on NYA lists the authors", () => {
  assert.deepEqual(prPickNames(review, true), ["dana", "max"]);
});

test("picking a reviewer keeps only the PRs waiting on them", () => {
  assert.deepEqual(nums(filterPrs(mine, "", "alex", false)), [131, 57]);
  assert.deepEqual(nums(filterPrs(mine, "", "dana", false)), [118]);
});

test("a reviewer who already approved does not count as waited on", () => {
  assert.deepEqual(nums(filterPrs(mine, "", "olga", false)), []);
});

test("picking an author on NYA keeps their PRs", () => {
  assert.deepEqual(nums(filterPrs(review, "", "dana", true)), [204, 19]);
});

test("no search and no pick keeps everything", () => {
  assert.deepEqual(nums(filterPrs(mine, "  ", "", false)), [118, 131, 57, 12]);
});

test("search matches title, repo, number and names, ignoring case", () => {
  assert.deepEqual(nums(filterPrs(mine, "rds", "", false)), [118]);
  assert.deepEqual(nums(filterPrs(mine, "airflow", "", false)), [12]);
  assert.deepEqual(nums(filterPrs(mine, "#57", "", false)), [57]);
  assert.deepEqual(nums(filterPrs(mine, "131", "", false)), [131]);
  assert.deepEqual(nums(filterPrs(mine, "OLGA", "", false)), [131, 57]);
  assert.deepEqual(nums(filterPrs(review, "max", "", true)), [88]);
});

test("every word of the search has to match", () => {
  assert.deepEqual(nums(filterPrs(mine, "infra hpa", "", false)), [131]);
  assert.deepEqual(nums(filterPrs(mine, "infra vllm", "", false)), []);
});

test("search and picker combine", () => {
  assert.deepEqual(nums(filterPrs(mine, "vllm", "alex", false)), [57]);
  assert.deepEqual(nums(filterPrs(mine, "rds", "alex", false)), []);
});

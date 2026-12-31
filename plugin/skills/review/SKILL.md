---
name: review
description: Review the open Green Chains threads, longest waiting first, and suggest a nudge or next step for each. Use when the user asks to review chains, asks what is stuck or waiting, or runs /green-chains:review.
---

# Review open chains

1. Call `list_open_threads`. It returns the open threads, longest waiting first, with the current bead, who it waits on and for how long in working time, and how many slots are free.
2. For each thread, in that order, give one line: the title, the stage it stopped at, who it waits on and for how long, and one suggested next step. Examples: "nudge Alex on the PR", "apply in prod, approvals are in", "ask the requester if this is still needed".
3. Call `show_thread` only for a thread whose next step is unclear from the list.
4. Point out threads that look finished or abandoned and ask the user whether to finish or drop them. Do not finish or drop a thread without the user's word.
5. If the user gives news on a thread during the review (approved, merged, no longer needed), record it right away with `add_bead`, `update_bead` or `finish_thread`.

End with the number of free slots out of the limit.

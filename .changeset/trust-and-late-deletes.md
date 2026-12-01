---
"@streamline-pulse/creeba-mesh": patch
"@streamline-pulse/creeba-oplog": patch
---

Trust and convergence fixes.

- creeba-mesh: only a certificate signed by the super-peer key makes a super-peer; a certificate signed by an org key claiming `superPeer` no longer opens every org. `verifyMembership` now tells it through `superPeer` on an accepted verdict.
- creeba-mesh: a peer whose certificates expired or were revoked is forgotten at its next evaluation instead of staying trusted.
- creeba-oplog: an older delete arriving after a newer write no longer erases that write; the fields written after the delete are put back from the journal, so every arrival order converges to what `replay` gives.

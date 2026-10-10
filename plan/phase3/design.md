# Phase 3 working design (scratch, gitignored)

User decisions (2026-10-05): one commit per task; 3.12 excluded; 3.11 skipped
(no probe harness); L2 access to interposed region served in phase 3 (pull 4.0
dispatch half forward).

## 3.0
- paging feature `nested` -> CHUNK_SIZE 128 MiB; hv-core nested = config/nested +
  paging/nested; hv-loader gets own `nested` feature (xtask comment: no reliance
  on feature unification).
- FRAME_STATE_SIZE derived = state_bytes(CHUNK_FRAMES) rounded to frames (4 frames
  insufficient at 32768 frames: 17256 B). LAYOUT bump 2 -> 3.

## L0 tracking (3.2)
- tracked = property of the L0 tree leaf: 4K, present, RX, !W, AVL bit 9.
  No map record. track/untrack under map write lock for exclusion.
- Npt::fault: Kind::Ram + write + leaf tracked -> Outcome::Tracked{page};
  read/exec on tracked leaf -> Filled (spurious).
- compaction: branching() also true if any entry is tracked leaf.
- Translation.writable = true for tracked pages (guest may write; trap is impl).
- budget: Npt::track refuses if split would exceed TRACKING_BUDGET tables
  (cost computed from find() level before splitting). count kept in Npt.
- track returns Result<(), NptError> (no Change; composer settles via
  Npt::settle_tracking -> coherence barrier w/o meaning bump).
- "on_tightened": implemented as counter Npt::tightened() advanced inside
  barrier() for Change::Tightened, before coherence barrier. Composer zaps lazily:
  root.epoch != tightened -> zap at next L2 entry (after before_entry fence).
- exits arm for Outcome::Tracked in 3.2: untrack + resume (complete for 3.2);
  upgraded in 3.6.

## Composer (3.3)
- pool: contiguous run of 8192 frames from chunk; metadata, tracker, roots in pool
  frames (never heap). per-CPU reserve (List from frames.rs), >= 4.
- composed entry states: 0, FROZEN (non-present marker, bit 62?), table, leaf.
- retire(table): swap every entry to FROZEN, recurse into child tables, push on
  retire list, unregister shadow(s).
- frame reuse: retire list -> barrier (hardware) -> RCU synchronize (software:
  per-CPU odd/even counters around fills) -> pool.
- fill protocol: rcu enter; e0 = npt.tightened(); L1 walk (chain); L0 answer;
  descend verifying table sources vs chain (mismatch -> zap+retire+recreate);
  create+register (tracker lock) BEFORE link; cmpxchg leaf; fence; re-read chain
  entries from L1 memory (exact compare incl A/D); e1 = tightened; mismatch ->
  undo leaf + links created this attempt; rcu exit.
  (No per-table generations needed: re-read validation sound under x86 TSO.)
- metadata per table: source (Structural | Shadow{page,parent snapshot masked AD}
  | Split{leaf masked AD}), chain perms, L2 base, level, root, mapping {base,
  width, ratio, count}, next-shadow links [2] (Long5 root has 2), write counter.
- tracker: open addressing, page -> head of intrusive shadow list; tier
  Pending/Tracked; under Mutex. Capacity 16384.
- roots: capacity 4*ncpu + 16 warm (strong slot refs never fill it); key
  {l1_ncr3 page, format (Legacy2{pse}|Pae3|Long4|Long5), nxe, l1_pat}; FoF flag
  (cleared at flush-point zap); epoch; Long5 PML4 source re-sourcing.
- format mapping composed level -> chain index / child source:
  Long4: root<->PML4(ncr3); PDPT<-PML4E; PD<-PDPTE (1G leaf -> split); PT<-PDE.
  Long5: root<->PML4 (=PML5[0]) + Whole dep on PML5 page entry 0.
  Pae3: root structural; PDPT<->ncr3 page (base ncr3&0xFE0, 4 entries); PD<-PDPTE;
        PT<-PDE (2M leaf -> split).
  Legacy2: root, PDPT structural; PD_j <-> ncr3 page (base 1024j, w4, ratio 2,
        count 256); PT <- PDE (base 2048*(m%2), w4, ratio1); 4M leaf -> split.
  g >= 4G (legacy formats) or >= 2^48 (Long5) -> L0 unmappable (stop, DEC-26).
- flood: per-shadow-table write counter (>32 w/o fill through table) -> FoF.
  unemulatable trapped write -> same fallback (untrack + FoF).
- resync judge (nested): links compare parent snapshot; leaves: frame == p
  (RAM identity), perms subset of chain^entry, memtype, W needs D=1; non-RAM
  leaves zapped conservatively.

## Known accepted gap
- composed W leaf onto an L1 page that only later becomes tracked is not zapped
  (L1 mapping its own NPT page writable into L2; absurd). Document.

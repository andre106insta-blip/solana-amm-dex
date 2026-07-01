# solana-amm-dex

A constant-product (x·y=k) **AMM DEX program for Solana**, written in Rust with
Anchor — the Solana counterpart of [`evm-amm-dex`](../evm-amm-dex): the same DEX,
the same 0.30% fee and k-invariant, expressed in Solana's account model.

> Built and verified with `anchor build` (Anchor 1.1.2 / Agave 3.x) — ships the
> program `.so` and a generated IDL.

## Instructions

| Instruction | What it does |
|---|---|
| `initialize_pool` | Creates the pool PDA, its two **PDA-owned token vaults**, and the **LP mint** whose authority is the pool PDA. |
| `add_liquidity` | Deposits both tokens; mints LP (first deposit = `√(a·b) − MINIMUM_LIQUIDITY`, later = proportional min). |
| `remove_liquidity` | Burns LP and returns the proportional share of both reserves. |
| `swap_a_to_b` | Swaps A→B net of the 0.30% fee, with a `min_out` slippage guard. |

## Solana-specific design

- **PDA vaults & LP authority** — the pool is a PDA (`seeds = ["pool", mint_a,
  mint_b]`); it owns both token vaults and is the LP mint authority, so all
  payouts are signed by the program via `with_signer(seeds)`.
- **CPI into the SPL Token program** for every transfer / mint / burn.
- **Stack-frame conscious** — account contexts box their token accounts
  (`Box<Account<..>>`) to stay within Solana's 4 KB stack limit.
- **Overflow-checked math**; swap math lives in the pure `get_amount_out`
  function (unit-testable off-chain).

## Build

```bash
anchor build          # compiles the program to BPF + emits the IDL
anchor test           # runs against a local validator (litesvm)
```

## Scope

Reference implementation for review. A production deployment would add
`transfer_checked` with decimals, a protocol-fee switch, an oracle/TWAP, and an
audit — deliberate next steps.

//! solana-amm-dex — a constant-product (x*y=k) AMM DEX program for Solana.
//!
//! The Solana/Anchor counterpart of the Solidity `evm-amm-dex`: the same DEX,
//! the same 0.30% fee and k-invariant, expressed in Solana's account model with
//! PDA-owned token vaults and a PDA-authority LP mint.

use anchor_lang::prelude::*;
use anchor_spl::token::{self, Burn, Mint, MintTo, Token, TokenAccount, Transfer};

declare_id!("Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS");

const FEE_NUM: u128 = 997; // 0.30% fee => keep 997/1000
const FEE_DEN: u128 = 1000;
const MINIMUM_LIQUIDITY: u64 = 1000;

#[program]
pub mod amm {
    use super::*;

    /// Create a pool for an ordered token pair, its two PDA vaults and its LP mint.
    pub fn initialize_pool(ctx: Context<InitializePool>) -> Result<()> {
        let pool = &mut ctx.accounts.pool;
        pool.token_a_mint = ctx.accounts.token_a_mint.key();
        pool.token_b_mint = ctx.accounts.token_b_mint.key();
        pool.token_a_vault = ctx.accounts.token_a_vault.key();
        pool.token_b_vault = ctx.accounts.token_b_vault.key();
        pool.lp_mint = ctx.accounts.lp_mint.key();
        pool.bump = ctx.bumps.pool;
        Ok(())
    }

    /// Deposit both tokens and receive LP tokens.
    pub fn add_liquidity(ctx: Context<AddLiquidity>, amount_a: u64, amount_b: u64) -> Result<()> {
        require!(amount_a > 0 && amount_b > 0, AmmError::InvalidAmount);

        let reserve_a = ctx.accounts.token_a_vault.amount as u128;
        let reserve_b = ctx.accounts.token_b_vault.amount as u128;
        let supply = ctx.accounts.lp_mint.supply as u128;

        // Pull the deposit in (authority = user).
        token::transfer(ctx.accounts.transfer_in_a(), amount_a)?;
        token::transfer(ctx.accounts.transfer_in_b(), amount_b)?;

        let liquidity: u64 = if supply == 0 {
            let l = integer_sqrt((amount_a as u128) * (amount_b as u128));
            require!(l > MINIMUM_LIQUIDITY as u128, AmmError::InsufficientLiquidity);
            (l - MINIMUM_LIQUIDITY as u128) as u64
        } else {
            let la = (amount_a as u128) * supply / reserve_a;
            let lb = (amount_b as u128) * supply / reserve_b;
            core::cmp::min(la, lb) as u64
        };
        require!(liquidity > 0, AmmError::InsufficientLiquidity);

        let token_a = ctx.accounts.pool.token_a_mint;
        let token_b = ctx.accounts.pool.token_b_mint;
        let bump = ctx.accounts.pool.bump;
        let seeds: &[&[u8]] = &[b"pool", token_a.as_ref(), token_b.as_ref(), &[bump]];
        token::mint_to(ctx.accounts.mint_lp().with_signer(&[seeds]), liquidity)?;
        Ok(())
    }

    /// Burn LP tokens and withdraw the proportional share of both reserves.
    pub fn remove_liquidity(ctx: Context<RemoveLiquidity>, liquidity: u64) -> Result<()> {
        require!(liquidity > 0, AmmError::InvalidAmount);
        let reserve_a = ctx.accounts.token_a_vault.amount as u128;
        let reserve_b = ctx.accounts.token_b_vault.amount as u128;
        let supply = ctx.accounts.lp_mint.supply as u128;
        require!(supply > 0, AmmError::InsufficientLiquidity);

        let amount_a = ((liquidity as u128) * reserve_a / supply) as u64;
        let amount_b = ((liquidity as u128) * reserve_b / supply) as u64;
        require!(amount_a > 0 && amount_b > 0, AmmError::InsufficientLiquidity);

        token::burn(ctx.accounts.burn_lp(), liquidity)?;

        let token_a = ctx.accounts.pool.token_a_mint;
        let token_b = ctx.accounts.pool.token_b_mint;
        let bump = ctx.accounts.pool.bump;
        let seeds: &[&[u8]] = &[b"pool", token_a.as_ref(), token_b.as_ref(), &[bump]];
        token::transfer(ctx.accounts.transfer_out_a().with_signer(&[seeds]), amount_a)?;
        token::transfer(ctx.accounts.transfer_out_b().with_signer(&[seeds]), amount_b)?;
        Ok(())
    }

    /// Swap `amount_in` of token A for token B (net of the 0.30% fee).
    pub fn swap_a_to_b(ctx: Context<Swap>, amount_in: u64, min_out: u64) -> Result<()> {
        require!(amount_in > 0, AmmError::InvalidAmount);
        let reserve_in = ctx.accounts.token_a_vault.amount as u128;
        let reserve_out = ctx.accounts.token_b_vault.amount as u128;
        require!(reserve_in > 0 && reserve_out > 0, AmmError::InsufficientLiquidity);

        let amount_out = get_amount_out(amount_in as u128, reserve_in, reserve_out) as u64;
        require!(amount_out >= min_out, AmmError::SlippageExceeded);

        // in: user -> vault_a (authority = user)
        token::transfer(ctx.accounts.transfer_in_a(), amount_in)?;
        // out: vault_b -> user (authority = pool PDA)
        let token_a = ctx.accounts.pool.token_a_mint;
        let token_b = ctx.accounts.pool.token_b_mint;
        let bump = ctx.accounts.pool.bump;
        let seeds: &[&[u8]] = &[b"pool", token_a.as_ref(), token_b.as_ref(), &[bump]];
        token::transfer(ctx.accounts.transfer_out_b().with_signer(&[seeds]), amount_out)?;
        Ok(())
    }
}

/// Uniswap-V2 output formula, net of the 0.30% fee.
pub fn get_amount_out(amount_in: u128, reserve_in: u128, reserve_out: u128) -> u128 {
    let amount_in_with_fee = amount_in * FEE_NUM;
    let numerator = amount_in_with_fee * reserve_out;
    let denominator = reserve_in * FEE_DEN + amount_in_with_fee;
    numerator / denominator
}

fn integer_sqrt(y: u128) -> u128 {
    if y > 3 {
        let mut z = y;
        let mut x = y / 2 + 1;
        while x < z {
            z = x;
            x = (y / x + x) / 2;
        }
        z
    } else if y != 0 {
        1
    } else {
        0
    }
}

#[account]
pub struct Pool {
    pub token_a_mint: Pubkey,
    pub token_b_mint: Pubkey,
    pub token_a_vault: Pubkey,
    pub token_b_vault: Pubkey,
    pub lp_mint: Pubkey,
    pub bump: u8,
}

impl Pool {
    pub const LEN: usize = 32 * 5 + 1;
}

#[error_code]
pub enum AmmError {
    #[msg("Amount must be greater than zero")]
    InvalidAmount,
    #[msg("Insufficient liquidity")]
    InsufficientLiquidity,
    #[msg("Slippage tolerance exceeded")]
    SlippageExceeded,
}

// ───────────────────────── Accounts ─────────────────────────

#[derive(Accounts)]
pub struct InitializePool<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,

    pub token_a_mint: Box<Account<'info, Mint>>,
    pub token_b_mint: Box<Account<'info, Mint>>,

    #[account(
        init,
        payer = payer,
        space = 8 + Pool::LEN,
        seeds = [b"pool", token_a_mint.key().as_ref(), token_b_mint.key().as_ref()],
        bump
    )]
    pub pool: Account<'info, Pool>,

    #[account(
        init, payer = payer,
        seeds = [b"vault_a", pool.key().as_ref()], bump,
        token::mint = token_a_mint,
        token::authority = pool,
    )]
    pub token_a_vault: Box<Account<'info, TokenAccount>>,

    #[account(
        init, payer = payer,
        seeds = [b"vault_b", pool.key().as_ref()], bump,
        token::mint = token_b_mint,
        token::authority = pool,
    )]
    pub token_b_vault: Box<Account<'info, TokenAccount>>,

    #[account(
        init, payer = payer,
        seeds = [b"lp_mint", pool.key().as_ref()], bump,
        mint::decimals = 6,
        mint::authority = pool,
    )]
    pub lp_mint: Box<Account<'info, Mint>>,

    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct AddLiquidity<'info> {
    #[account(
        seeds = [b"pool", pool.token_a_mint.as_ref(), pool.token_b_mint.as_ref()],
        bump = pool.bump
    )]
    pub pool: Account<'info, Pool>,
    #[account(mut, address = pool.token_a_vault)]
    pub token_a_vault: Box<Account<'info, TokenAccount>>,
    #[account(mut, address = pool.token_b_vault)]
    pub token_b_vault: Box<Account<'info, TokenAccount>>,
    #[account(mut, address = pool.lp_mint)]
    pub lp_mint: Box<Account<'info, Mint>>,
    #[account(mut, token::mint = pool.token_a_mint, token::authority = user)]
    pub user_a: Box<Account<'info, TokenAccount>>,
    #[account(mut, token::mint = pool.token_b_mint, token::authority = user)]
    pub user_b: Box<Account<'info, TokenAccount>>,
    #[account(mut, token::mint = pool.lp_mint, token::authority = user)]
    pub user_lp: Box<Account<'info, TokenAccount>>,
    pub user: Signer<'info>,
    pub token_program: Program<'info, Token>,
}

impl<'info> AddLiquidity<'info> {
    fn transfer_in_a(&self) -> CpiContext<'_, '_, '_, 'info, Transfer<'info>> {
        CpiContext::new(
            self.token_program.key(),
            Transfer {
                from: self.user_a.to_account_info(),
                to: self.token_a_vault.to_account_info(),
                authority: self.user.to_account_info(),
            },
        )
    }
    fn transfer_in_b(&self) -> CpiContext<'_, '_, '_, 'info, Transfer<'info>> {
        CpiContext::new(
            self.token_program.key(),
            Transfer {
                from: self.user_b.to_account_info(),
                to: self.token_b_vault.to_account_info(),
                authority: self.user.to_account_info(),
            },
        )
    }
    fn mint_lp(&self) -> CpiContext<'_, '_, '_, 'info, MintTo<'info>> {
        CpiContext::new(
            self.token_program.key(),
            MintTo {
                mint: self.lp_mint.to_account_info(),
                to: self.user_lp.to_account_info(),
                authority: self.pool.to_account_info(),
            },
        )
    }
}

#[derive(Accounts)]
pub struct RemoveLiquidity<'info> {
    #[account(
        seeds = [b"pool", pool.token_a_mint.as_ref(), pool.token_b_mint.as_ref()],
        bump = pool.bump
    )]
    pub pool: Account<'info, Pool>,
    #[account(mut, address = pool.token_a_vault)]
    pub token_a_vault: Box<Account<'info, TokenAccount>>,
    #[account(mut, address = pool.token_b_vault)]
    pub token_b_vault: Box<Account<'info, TokenAccount>>,
    #[account(mut, address = pool.lp_mint)]
    pub lp_mint: Box<Account<'info, Mint>>,
    #[account(mut, token::mint = pool.token_a_mint, token::authority = user)]
    pub user_a: Box<Account<'info, TokenAccount>>,
    #[account(mut, token::mint = pool.token_b_mint, token::authority = user)]
    pub user_b: Box<Account<'info, TokenAccount>>,
    #[account(mut, token::mint = pool.lp_mint, token::authority = user)]
    pub user_lp: Box<Account<'info, TokenAccount>>,
    pub user: Signer<'info>,
    pub token_program: Program<'info, Token>,
}

impl<'info> RemoveLiquidity<'info> {
    fn burn_lp(&self) -> CpiContext<'_, '_, '_, 'info, Burn<'info>> {
        CpiContext::new(
            self.token_program.key(),
            Burn {
                mint: self.lp_mint.to_account_info(),
                from: self.user_lp.to_account_info(),
                authority: self.user.to_account_info(),
            },
        )
    }
    fn transfer_out_a(&self) -> CpiContext<'_, '_, '_, 'info, Transfer<'info>> {
        CpiContext::new(
            self.token_program.key(),
            Transfer {
                from: self.token_a_vault.to_account_info(),
                to: self.user_a.to_account_info(),
                authority: self.pool.to_account_info(),
            },
        )
    }
    fn transfer_out_b(&self) -> CpiContext<'_, '_, '_, 'info, Transfer<'info>> {
        CpiContext::new(
            self.token_program.key(),
            Transfer {
                from: self.token_b_vault.to_account_info(),
                to: self.user_b.to_account_info(),
                authority: self.pool.to_account_info(),
            },
        )
    }
}

#[derive(Accounts)]
pub struct Swap<'info> {
    #[account(
        seeds = [b"pool", pool.token_a_mint.as_ref(), pool.token_b_mint.as_ref()],
        bump = pool.bump
    )]
    pub pool: Account<'info, Pool>,
    #[account(mut, address = pool.token_a_vault)]
    pub token_a_vault: Box<Account<'info, TokenAccount>>,
    #[account(mut, address = pool.token_b_vault)]
    pub token_b_vault: Box<Account<'info, TokenAccount>>,
    #[account(mut, token::mint = pool.token_a_mint, token::authority = user)]
    pub user_a: Box<Account<'info, TokenAccount>>,
    #[account(mut, token::mint = pool.token_b_mint, token::authority = user)]
    pub user_b: Box<Account<'info, TokenAccount>>,
    pub user: Signer<'info>,
    pub token_program: Program<'info, Token>,
}

impl<'info> Swap<'info> {
    fn transfer_in_a(&self) -> CpiContext<'_, '_, '_, 'info, Transfer<'info>> {
        CpiContext::new(
            self.token_program.key(),
            Transfer {
                from: self.user_a.to_account_info(),
                to: self.token_a_vault.to_account_info(),
                authority: self.user.to_account_info(),
            },
        )
    }
    fn transfer_out_b(&self) -> CpiContext<'_, '_, '_, 'info, Transfer<'info>> {
        CpiContext::new(
            self.token_program.key(),
            Transfer {
                from: self.token_b_vault.to_account_info(),
                to: self.user_b.to_account_info(),
                authority: self.pool.to_account_info(),
            },
        )
    }
}

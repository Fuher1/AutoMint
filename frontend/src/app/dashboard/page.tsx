'use client';
import { useState } from 'react';
import { motion, AnimatePresence } from 'framer-motion';
import { Bot, RefreshCw, Loader2, AlertCircle, ArrowRight, Sparkles } from 'lucide-react';
import Link from 'next/link';
import { useWallet } from '@/hooks/useWallet';
import { useAccrual } from '@/hooks/useAccrual';
import { PointsCounter } from '@/components/dashboard/PointsCounter';
import { ClaimButton } from '@/components/dashboard/ClaimButton';
import { BotCard } from '@/components/dashboard/BotCard';
import { ListBotModal } from '@/components/marketplace/ListBotModal';
import { CardSkeleton, BotCardSkeleton } from '@/components/ui/Skeleton';
import { useMarketplace } from '@/hooks/useMarketplace';
import { TIER_META } from '@/types';
import type { BotNFT } from '@/types';
import { validateUsername, sanitizeUsername } from '@/lib/validation';

export default function DashboardPage() {
  const { isConnected, connect, isConnecting } = useWallet();
  const {
    data: isRegistered,
    isLoading: isCheckingRegistration,
    isError: isRegError,
    error: regError,
    refetch: refetchReg,
    isRefetching: isRegRefetching,
  } = useRegistered();

  const {
    data: profilePoints,
    isError: isProfileError,
    error: profileError,
    refetch: refetchProfilePoints,
    isRefetching: isProfilePointsRefetching,
  } = useProfilePoints();

  // #373: the greeting prefers `display_name` (original casing) over the
  // normalized `username`, so the profile record is still needed alongside
  // the points-only query used by the counter.
  const { data: profile } = useProfile();

  const {
    data: botIds,
    isError: isBotsError,
    error: botsError,
    refetch: refetchBots,
    isRefetching: isBotsRefetching,
  } = useBots();

  const {
    isError: isAccrualError,
    error: accrualError,
    refetch: refetchAccrual,
    isRefetching: isAccrualRefetching,
  } = useAccrualState();

  const {
    data: bots,
    isError: isBotsDetailsError,
    error: botsDetailsError,
    refetch: refetchBotsDetails,
    isRefetching: isBotsDetailsRefetching,
  } = useAllBotDetails(botIds || []);

  const { listBot, isListing } = useMarketplace(publicKey);
  const [username, setUsername] = useState('');
  const [usernameError, setUsernameError] = useState<string | null>(null);
  const [listingBot, setListingBot] = useState<BotNFT | null>(null);

  // Validate username on change
  const handleUsernameChange = (value: string) => {
    // Sanitize input in real-time
    const sanitized = sanitizeUsername(value);
    setUsername(sanitized);
    
    // Validate and show errors
    if (sanitized.length > 0) {
      const validation = validateUsername(sanitized);
      setUsernameError(validation.valid ? null : validation.error || null);
    } else {
      setUsernameError(null);
    }
  };

  // Check if registration button should be enabled
  const canRegister = username.trim().length >= 3 && !usernameError && !isRegistering;

  // ── Not connected ──────────────────────────────────────────────────────────
  if (!isConnected) {
    return (
      <div className="mx-auto max-w-7xl px-6 py-8">
        <div className="flex min-h-[400px] flex-col items-center justify-center rounded-2xl border border-liner bg-card p-12 text-center">
          <div className="flex h-16 w-16 items-center justify-center rounded-2xl bg-card-2">
            <Wallet className="h-8 w-8 text-muted" aria-hidden="true" />
          </div>
          <h2 className="mt-4 font-display text-2xl font-semibold text-text">
            Connect Your Wallet
          </h2>
          <p className="mt-2 text-sm text-muted">
            Connect your Freighter wallet to access your dashboard and manage your AI bot NFTs.
          </p>
          <button
            onClick={connect}
            disabled={isConnecting}
            className={clsx(
              "mt-6 flex items-center gap-2 rounded-xl bg-gold/10 px-6 py-3",
              "text-sm font-medium text-gold border border-gold/30",
              "transition-all hover:bg-gold/20 hover:border-gold/50",
              "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring",
              "disabled:cursor-not-allowed disabled:opacity-50",
            )}
          >
            {isConnecting ? (
              <>
                <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
                Connecting...
              </>
            ) : (
              <>
                <Wallet className="h-4 w-4" aria-hidden="true" />
                Connect Wallet
              </>
            )}
          </button>
        </div>
      </div>
    );
  }

  // Loading state - show skeletons while queries are in flight
  if (isLoading) {
    return (
      <div
        className="mx-auto max-w-7xl px-6 py-8"
        role="status"
        aria-busy="true"
        aria-label="Loading dashboard"
      >
        <span className="sr-only">Loading dashboard...</span>

        <div className="mb-8">
          <Skeleton className="h-8 w-56" />
          <Skeleton className="mt-3 h-4 w-72" />
        </div>

        <div className="grid gap-6 lg:grid-cols-2">
          {/* Left column — points, claim, upgrade */}
          <div className="flex flex-col gap-6">
            <div className="rounded-2xl border border-liner bg-card p-5">
              <div className="flex items-center gap-3">
                <Skeleton className="h-11 w-11 rounded-xl" />
                <div className="flex flex-col gap-2">
                  <Skeleton className="h-4 w-28" />
                  <Skeleton className="h-3 w-16" />
                </div>
              </div>
              <Skeleton className="mt-4 h-7 w-48" />
              <div className="mt-4 grid grid-cols-2 gap-3">
                <Skeleton className="h-14 rounded-lg" />
                <Skeleton className="h-14 rounded-lg" />
              </div>
              <Skeleton className="mt-4 h-10 w-full rounded-xl" />
            </div>
            <Skeleton className="h-24 w-full rounded-2xl" />
          </div>

          {/* Right column — bot grid */}
          <div className="flex flex-col gap-6">
            <div className="flex items-center justify-between">
              <Skeleton className="h-6 w-32" />
              <Skeleton className="h-4 w-20" />
            </div>
            <div className="grid gap-4 sm:grid-cols-2">
              <Skeleton className="h-48 w-full rounded-2xl" />
              <Skeleton className="h-48 w-full rounded-2xl" />
            </div>
          </div>
        </div>
      </div>
    );
  }

  // Error state for registration or initial query failures
  if (isRegError) {
    return (
      <div className="mx-auto max-w-7xl px-6 py-8">
        <ErrorState
          error={regError}
          title="Failed to Load Account Status"
          message="Could not verify your registration status with the Soroban registry contract."
          onRetry={handleRetryAll}
          isRetrying={isRetrying}
          data-testid="dashboard-error-state"
        />
      </div>
    );
  }

  return (
    <div className="max-w-5xl mx-auto px-4 sm:px-6 py-8">

      {/* ── Registration banner (shown only when not registered) ── */}
      <AnimatePresence>
        {!registered && (
          <motion.div
            key="register-banner"
            initial={{ opacity: 0, y: -12 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -12 }}
            transition={{ duration: 0.3 }}
            className="mb-8 rounded-2xl p-6"
            style={{
              background: 'linear-gradient(135deg, rgba(52,224,138,0.08) 0%, rgba(52,224,138,0.04) 100%)',
              border: '1px solid rgba(52,224,138,0.3)',
            }}
          >
            <div className="flex items-start gap-4">
              <div
                className="shrink-0 w-11 h-11 rounded-2xl flex items-center justify-center"
                style={{ background: 'rgba(52,224,138,0.15)' }}
              >
                <Sparkles className="w-5 h-5" style={{ color: 'var(--green)' }} />
              </div>
              <div className="flex-1 min-w-0">
                <p className="font-bold text-sm mb-0.5" style={{ fontFamily: "'Sora', sans-serif", color: 'var(--text)' }}>
                  Claim your free Basic Bot
                </p>
                <p className="text-xs mb-4" style={{ color: 'var(--muted)' }}>
                  Pick a username to register on-chain and instantly start earning $AMT.
                </p>
                <div className="flex flex-col sm:flex-row gap-2">
                  <div className="flex-1">
                    <input
                      type="text"
                      value={username}
                      onChange={(e) => handleUsernameChange(e.target.value)}
                      placeholder="Choose a username (3-20 chars)"
                      className="w-full rounded-xl px-4 py-2.5 text-sm outline-none transition-all"
                      style={{
                        background: 'var(--card-2)',
                        border: `1px solid ${usernameError ? 'var(--red)' : 'var(--liner)'}`,
                        color: 'var(--text)',
                      }}
                      onFocus={(e) => !usernameError && (e.currentTarget.style.borderColor = 'var(--green)')}
                      onBlur={(e) => (e.currentTarget.style.borderColor = usernameError ? 'var(--red)' : 'var(--liner)')}
                      onKeyDown={(e) => e.key === 'Enter' && canRegister && register(username.trim())}
                    />
                    {usernameError && (
                      <p className="text-xs mt-1" style={{ color: 'var(--red)' }}>
                        {usernameError}
                      </p>
                    )}
                  </div>
                  <button
                    onClick={() => canRegister && register(username.trim())}
                    disabled={!canRegister}
                    className="btn-primary shrink-0"
                    style={{ whiteSpace: 'nowrap' }}
                  >
                    {isRegistering ? (
                      <><Loader2 className="w-4 h-4 animate-spin" /> Registering…</>
                    ) : (
                      'Register & Start Mining'
                    )}
                  </button>
                </div>
              </div>
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* ── Page header ───────────────────────────────────────────────────── */}
      <div className="flex items-center justify-between mb-8">
        <div>
          <h1
            className="font-black uppercase tracking-tight"
            style={{ fontFamily: "'Sora', sans-serif", fontSize: '26px', color: 'var(--text)' }}
          >
            {registered
              ? <>GM, <span style={{ color: 'var(--green)' }}>{profile?.username ?? 'Miner'}</span> 👋</>
              : 'Your Dashboard'
            }
          </h1>
          <p className="text-sm mt-0.5" style={{ color: 'var(--muted)' }}>
            {registered
              ? 'Your bots are mining 24/7 on Stellar'
              : 'Register above to start earning $AMT'
            }
          </p>
          <div className="mt-6">
            <RegistrationBanner />
          </div>
        </div>
      </div>
    );
  }

  // Registered state - show dashboard with error handling for sub-queries
  return (
    <div className="mx-auto max-w-7xl px-6 py-8">
      <div className="mb-8">
        <h1 className="font-display text-3xl font-bold text-text sm:text-4xl">
          Welcome back, {profile?.display_name || profile?.username || "User"}!
        </h1>
        <p className="mt-2 text-sm text-muted">
          Track your points and manage your AI bot collection.
        </p>
      </div>

      {isAnyError && (
        <div className="mb-6">
          <ErrorState
            error={activeError}
            title="Partial Data Outage"
            message="Some dashboard metrics could not be synchronized with the Stellar network."
            onRetry={handleRetryAll}
            isRetrying={isRetrying}
            compact
            data-testid="dashboard-suberror-state"
          />
        </div>
      )}

      <div className="grid gap-6 lg:grid-cols-2">
        {/* Left column */}
        <div className="flex flex-col gap-6">
          {/* Points Counter */}
          <PointsCounter
            points={isLoading ? BigInt(0) : profilePoints || BigInt(0)}
            rate={isLoading ? 0 : totalRate}
            bots={isLoading ? [] : bots || []}
            amtBalance={isLoading ? BigInt(0) : amtBalance ?? BigInt(0)}
            amtDecimals={amtDecimals}
          />

          {/* Claim Button */}
          {pendingPoints > BigInt(0) && !isLoading && (
            <ClaimButton
              pendingPoints={pendingPoints}
              onClaim={handleClaim}
              isClaiming={claim.isPending}
              isPaused={claimPaused}
            />
          )}

          {/* Upgrade Prompt */}
          <UpgradePrompt currentRate={totalRate} />

          {/* Paid tier purchase (mint_tier) */}
          <TierShop />
        </div>

        {/* Right column - Bot Grid */}
        <div className="flex flex-col gap-6">
          <div className="flex items-center justify-between">
            <h2 className="font-display text-lg font-semibold text-text">Your Bots</h2>
            <span className="text-sm text-muted">{isLoading ? "loading..." : bots?.length || 0} owned</span>
          </div>

          {isBotsError || isBotsDetailsError ? (
            <ErrorState
              error={botsError || botsDetailsError}
              title="Failed to Load Bots"
              message="Could not retrieve your NFT bots from the contract."
              onRetry={() => {
                refetchBots();
                refetchBotsDetails();
              }}
              isRetrying={isBotsRefetching || isBotsDetailsRefetching}
              compact
              data-testid="bots-error-state"
            />
          ) : isLoading ? (
            <div className="rounded-2xl border border-liner bg-card p-5">
              <div className="flex items-center gap-3">
                <Skeleton className="h-11 w-11 rounded-xl" />
                <div className="flex flex-col gap-2">
                  <Skeleton className="h-4 w-28" />
                  <Skeleton className="h-3 w-16" />
                </div>
              </div>
              <Skeleton className="mt-4 h-6 w-16 rounded-full" />
            </div>
          ) : bots && bots.length > 0 ? (
            <div className="grid gap-4 sm:grid-cols-2">
              {bots.map((bot: BotNFT) => (
                <BotCard
                  key={bot.id.toString()}
                  bot={bot}
                  onSend={() => setSendingBot(bot)}
                />
              ))}
            </div>
          ) : (
            <div className="flex min-h-[200px] flex-col items-center justify-center rounded-2xl border border-liner bg-card p-8 text-center">
              <div className="flex h-12 w-12 items-center justify-center rounded-xl bg-card-2">
                <Bot className="h-6 w-6 text-muted" aria-hidden="true" />
              </div>
              <p className="mt-3 text-sm text-muted">
                No bots yet. Visit the marketplace to get started!
              </p>
            </div>
          )}
        </div>
      </div>

      <div className="mt-8">
        <OffersSection />
      </div>

      {sendingBot && (
        <SendBotModal bot={sendingBot} isOpen onClose={() => setSendingBot(null)} />
      )}
    </div>
  );
}
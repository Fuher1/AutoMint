'use client';
import { motion } from 'framer-motion';
import { Trophy, Medal, Bot } from 'lucide-react';
import Link from 'next/link';
import { truncateAddress } from '@/lib/stellar';
import { formatPoints } from '@/types';
import { LeaderboardRowSkeleton } from '@/components/ui/Skeleton';
import type { UserProfile } from '@/types';

interface LeaderboardTableProps {
  rankings: UserProfile[];
  currentUserAddress?: string | null;
  isLoading: boolean;
}

export interface LeaderboardTableProps {
  users: LeaderboardUser[];
  /** Connected wallet's public key — used to highlight the current user's row */
  currentAddress?: string | null;
  /**
   * The connected user's own standing. Pinned to the bottom of the table
   * when they fall outside the visible rows, so a user ranked #312 still
   * sees where they are. Omitted (or `null`) for a disconnected visitor,
   * and ignored when the user already has a row above.
   */
  currentUserRank?: UserRank | null;
  /**
   * Accrual state per address, fetched for all rows in one contract call
   * (`useLeaderboardAccruals`, #420). When present for a row, the row also
   * shows that user's lifetime accrued points.
   */
  accrualStates?: Record<string, AccrualState | null> | undefined;
  /**
   * User profiles per address, fetched for all rows in a single batch call
   * (`useProfiles`). Used to hydrate usernames without per-row `get_user` lookups.
   */
  profiles?: Record<string, UserProfile | null> | undefined;
}

const RANK_ICON: Record<number, { icon: string; color: string; label: string }> = {
  1: { icon: "🥇", color: "text-gold", label: "1st place" },
  2: { icon: "🥈", color: "text-tier-silver", label: "2nd place" },
  3: { icon: "🥉", color: "text-tier-bronze", label: "3rd place" },
};

function LeaderboardTableComponent({
  users,
  currentAddress,
  currentUserRank,
  accrualStates,
  profiles,
}: LeaderboardTableProps) {
  if (!users || users.length === 0) {
    return (
      <div data-testid="empty-leaderboard" className="text-muted text-sm text-center py-10">
        No leaderboard data available
      </div>
    );
  }

  const normalizedCurrentAddress = currentAddress?.toLowerCase() ?? null;

  // The pinned row exists to tell a user something the table above cannot.
  // Drop it when there is no connected wallet, when the contract had no
  // standing to report, and when the user already occupies a visible row —
  // a top-50 user gets the highlight, not a duplicate of themselves.
  const isAlreadyVisible =
    normalizedCurrentAddress !== null &&
    users.some((user) => user.address.toLowerCase() === normalizedCurrentAddress);
  const pinnedRank =
    normalizedCurrentAddress !== null && currentUserRank && !isAlreadyVisible
      ? currentUserRank
      : null;

  return (
    <div style={{ background: 'var(--card)', borderRadius: '20px', overflow: 'hidden' }}>
      {rankings.map((user, index) => {
        const rank = index + 1;
        const isMe = user.address === currentUserAddress;

        return (
          <Link key={user.address} href={`/user/${user.address}`}>
            <motion.div
              initial={{ opacity: 0, x: -8 }}
              animate={{ opacity: 1, x: 0 }}
              transition={{ delay: index * 0.03 }}
              className="flex items-center gap-4 px-5 py-4 transition-colors cursor-pointer"
              style={{
                background: isMe ? 'rgba(52,224,138,0.05)' : 'transparent',
                borderLeft: isMe ? '2px solid var(--green)' : '2px solid transparent',
                borderBottom: '1px solid var(--liner)',
              }}
              onMouseEnter={(e) => {
                e.currentTarget.style.background = isMe 
                  ? 'rgba(52,224,138,0.08)' 
                  : 'rgba(255,255,255,0.03)';
              }}
              onMouseLeave={(e) => {
                e.currentTarget.style.background = isMe 
                  ? 'rgba(52,224,138,0.05)' 
                  : 'transparent';
              }}
            >
              {/* Rank */}
              <div className="w-8 flex justify-center shrink-0">
                <RankBadge rank={rank} />
              </div>

              {/* Avatar */}
              <div
                className="w-9 h-9 rounded-xl flex items-center justify-center text-sm font-black shrink-0"
                style={{
                  background: `hsl(${(user.address.charCodeAt(0) * 37) % 360}, 40%, 18%)`,
                  color: `hsl(${(user.address.charCodeAt(0) * 37) % 360}, 60%, 65%)`,
                  fontFamily: "'Sora', sans-serif",
                }}
              >
                {user.username ? user.username[0].toUpperCase() : '?'}
              </div>

              {/* Name */}
              <div className="flex-1 min-w-0">
                <div className="flex items-center gap-2">
                  <span className="font-semibold text-sm truncate" style={{ color: 'var(--text)', fontFamily: "'Sora', sans-serif" }}>
                    {user.username || truncateAddress(user.address)}
                  </span>
                  {isMe && (
                    <span className="badge badge-green shrink-0" style={{ fontSize: '9px', padding: '2px 7px' }}>You</span>
                  )}
                </div>
                <div className="text-xs font-mono" style={{ color: 'var(--muted)', opacity: 0.6 }}>
                  {truncateAddress(user.address)}
                </div>
              </div>

              {/* Bots */}
              <div className="hidden sm:flex items-center gap-1 text-xs shrink-0" style={{ color: 'var(--muted)' }}>
                <Bot className="w-3 h-3" />
                {user.botCount}
              </div>

              {/* Points */}
              <div className="text-right shrink-0">
                <div className="font-black font-mono text-sm" style={{ fontFamily: "'Sora', sans-serif", color: rank <= 3 ? 'var(--gold)' : 'var(--text)' }}>
                  {formatPoints(user.totalPoints)}
                </div>
                <div className="text-xs" style={{ color: 'var(--muted)', opacity: 0.6 }}>pts</div>
              </div>
            </motion.div>
          </Link>
        );
      })}
    </div>
  );
}

export const LeaderboardTable = React.memo(LeaderboardTableComponent);

'use client';
import { useParams } from 'next/navigation';
import { motion } from 'framer-motion';
import { User, ExternalLink, Bot, Zap, Trophy, Calendar, ArrowLeft } from 'lucide-react';
import { useProfile } from '@/hooks/useProfiles';
import Link from 'next/link';
import { CardSkeleton } from '@/components/ui/Skeleton';
import { formatPoints } from '@/types';
import { truncateAddress } from '@/lib/stellar';
import { NETWORK } from '@/lib/constants';

export default function PublicProfilePage() {
  const params = useParams();
  const address = typeof params.address === 'string' ? params.address : null;
  const { data: profile, isLoading, error } = useProfile(address);

  const horizonUrl = address && NETWORK === 'MAINNET'
    ? `https://stellar.expert/explorer/public/account/${address}`
    : address ? `https://stellar.expert/explorer/testnet/account/${address}` : '';

  if (isLoading) {
    return (
      <div className="max-w-3xl mx-auto px-4 py-8 space-y-6">
        <CardSkeleton />
        <div className="grid grid-cols-2 sm:grid-cols-3 gap-4">
          {Array.from({ length: 3 }).map((_, i) => <CardSkeleton key={i} />)}
        </div>
      </div>
    );
  }

  if (error || !profile) {
    return (
      <div className="max-w-md mx-auto px-4 py-24 text-center">
        <div
          className="w-20 h-20 rounded-3xl flex items-center justify-center mx-auto mb-6"
          style={{ background: 'var(--card-2)' }}
        >
          <User className="w-10 h-10" style={{ color: 'var(--muted)' }} />
        </div>
        <h1 className="memefi-h2 mb-3" style={{ fontSize: '28px' }}>Profile Not Found</h1>
        <p className="mb-10" style={{ color: 'var(--muted)' }}>
          This user profile could not be found or has not been registered.
        </p>
        <Link href="/leaderboard" className="btn-primary inline-block">
          <ArrowLeft className="w-4 h-4 inline mr-2" />
          Back to Leaderboard
        </Link>
      </div>
    );
  }

  const regDate = profile.registeredAt
    ? new Date(Number(profile.registeredAt) * 1000).toLocaleDateString(undefined, { year: 'numeric', month: 'long', day: 'numeric' })
    : null;

  return (
    <div className="max-w-3xl mx-auto px-4 sm:px-6 py-8">
      <Link
        href="/leaderboard"
        className="inline-flex items-center gap-2 mb-6 transition-colors"
        style={{ color: 'var(--muted)' }}
        onMouseEnter={(e) => (e.currentTarget.style.color = 'var(--text)')}
        onMouseLeave={(e) => (e.currentTarget.style.color = 'var(--muted)')}
      >
        <ArrowLeft className="w-4 h-4" />
        Back to Leaderboard
      </Link>

      <h1 className="memefi-h2 mb-8" style={{ fontSize: '32px' }}>Public Profile</h1>

      {/* Identity card */}
      <motion.div
        initial={{ opacity: 0, y: 10 }}
        animate={{ opacity: 1, y: 0 }}
        className="mf-card mb-6"
        style={{ padding: '28px' }}
      >
        <div className="flex items-center gap-5">
          <div
            className="w-16 h-16 rounded-2xl flex items-center justify-center text-2xl font-black shrink-0"
            style={{
              background: `hsl(${(address?.charCodeAt(0) || 0) * 37 % 360}, 40%, 18%)`,
              border: '1px solid var(--liner)',
              fontFamily: "'Sora', sans-serif",
              color: `hsl(${(address?.charCodeAt(0) || 0) * 37 % 360}, 60%, 65%)`,
            }}
          >
            {profile.username?.[0]?.toUpperCase() ?? '?'}
          </div>
          <div className="flex-1 min-w-0">
            <h2
              className="font-black uppercase tracking-tight"
              style={{ fontFamily: "'Sora', sans-serif", fontSize: '20px', color: 'var(--text)' }}
            >
              {profile.username || 'Anonymous'}
            </h2>
            <div className="flex items-center gap-2 mt-1.5">
              <span className="text-xs font-mono truncate" style={{ color: 'var(--muted)' }}>
                {address ? truncateAddress(address, 10) : '—'}
              </span>
              {address && (
                <a href={horizonUrl} target="_blank" rel="noreferrer" aria-label="View on explorer" style={{ color: 'var(--muted)' }}>
                  <ExternalLink className="w-3 h-3" />
                </a>
              )}
            </div>
            {regDate && (
              <div className="flex items-center gap-1 mt-1 text-xs" style={{ color: 'var(--muted)', opacity: 0.6 }}>
                <Calendar className="w-3 h-3" />
                Joined {regDate}
              </div>
            )}
          </div>
          <div className="hidden sm:block text-right shrink-0">
            <div className="text-xs uppercase tracking-wider" style={{ color: 'var(--muted)' }}>Network</div>
            <div className="text-sm font-bold mt-0.5" style={{ color: 'var(--blue)', fontFamily: "'Sora', sans-serif" }}>{NETWORK}</div>
          </div>
        </div>
      </motion.div>

      {/* Stats */}
      <div className="grid grid-cols-2 sm:grid-cols-3 gap-4 mb-8">
        {[
          { icon: Zap,     label: 'TOTAL POINTS', value: formatPoints(profile.totalPoints),     color: 'var(--gold)' },
          { icon: Bot,     label: 'BOT FLEET',    value: String(profile.botCount),              color: 'var(--purple)' },
          { icon: Trophy,  label: '$AMT EARNED',  value: formatPoints(profile.claimedAmt),      color: 'var(--green)' },
        ].map(({ icon: Icon, label, value, color }, i) => (
          <motion.div
            key={label}
            initial={{ opacity: 0, y: 8 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ delay: i * 0.08 }}
            className="mf-card-2 text-center"
            style={{ padding: '20px 12px', borderRadius: '20px' }}
          >
            <Icon className="w-5 h-5 mx-auto mb-2" style={{ color }} />
            <div className="text-xs uppercase tracking-widest font-semibold mb-1" style={{ color: 'var(--muted)' }}>
              {label}
            </div>
            <div
              className="font-black"
              style={{ fontFamily: "'Sora', sans-serif", fontSize: '22px', color, lineHeight: 1 }}
            >
              {value}
            </div>
          </motion.div>
        ))}
      </div>
    </div>
  );
}

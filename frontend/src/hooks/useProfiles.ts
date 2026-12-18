'use client';
import { useQuery } from '@tanstack/react-query';
import { getUserProfile } from '@/lib/contracts';
import { POLL_INTERVAL_MS } from '@/lib/constants';
import type { UserProfile } from '@/types';

export function useProfile(address: string | null) {
  return useQuery<UserProfile | null>({
    queryKey: ['profile', address],
    queryFn: () => (address ? getUserProfile(address) : Promise.resolve(null)),
    enabled: !!address,
    refetchInterval: POLL_INTERVAL_MS,
    staleTime: 10000,
  });
}

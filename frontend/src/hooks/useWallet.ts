'use client';
import { useCallback, useEffect } from 'react';
import { toast } from 'sonner';
import { connectFreighter } from '@/lib/stellar';
import { useWalletStore } from '@/store/walletStore';
import { FREIGHTER_DOWNLOAD } from '@/lib/constants';

export function useWallet() {
  const store = useWalletStore();

  const connect = useCallback(async () => {
    store.setConnecting();
    try {
      const { publicKey, network } = await connectFreighter();
      store.setConnected(publicKey, network);
      toast.success('Wallet connected!');
    } catch (err) {
      const msg = err instanceof Error ? err.message : 'Connection failed';
      if (msg === 'FREIGHTER_NOT_INSTALLED') {
        store.setError('Freighter not installed');
        toast.error('Freighter not found. Installing now…', { duration: 3000 });
        window.open(FREIGHTER_DOWNLOAD, '_blank');
        return;
      }
      store.setError(msg);
      toast.error(msg, { duration: 6000 });
    }
  }, [store]);

  const disconnect = useCallback(() => {
    store.disconnect();
    toast.info('Wallet disconnected.');
  }, [store]);

  // Listen for Freighter account and network changes
  useEffect(() => {
    if (typeof window === 'undefined' || !store.publicKey) return;

    const handleAccountChanged = () => {
      toast.info('Wallet account changed. Please reconnect.', { duration: 5000 });
      store.disconnect();
    };

    const handleNetworkChanged = () => {
      toast.info('Network changed. Please reconnect your wallet.', { duration: 5000 });
      store.disconnect();
    };

    // Freighter emits events when account or network changes
    window.addEventListener('freighter:accountChanged', handleAccountChanged);
    window.addEventListener('freighter:networkChanged', handleNetworkChanged);

    return () => {
      window.removeEventListener('freighter:accountChanged', handleAccountChanged);
      window.removeEventListener('freighter:networkChanged', handleNetworkChanged);
    };
  }, [store, store.publicKey]);

  return {
    status: store.status,
    publicKey: store.publicKey,
    network: store.network,
    error: store.error,
    isConnected: store.status === 'connected' && !!store.publicKey,
    connect,
    disconnect,
  };
}

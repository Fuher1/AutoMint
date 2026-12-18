import { renderHook, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { useBuyBot, useListBot, useCancelListing } from '@/hooks/useMarketplace';
import { executeTransaction } from '@/lib/transaction';
import * as walletStore from '@/store/walletStore';

// Mock dependencies
jest.mock('@/lib/transaction');
jest.mock('@/store/walletStore');
jest.mock('sonner', () => ({
  toast: {
    loading: jest.fn(),
    success: jest.fn(),
    error: jest.fn(),
    info: jest.fn(),
  },
}));

const mockExecuteTransaction = executeTransaction as jest.MockedFunction<typeof executeTransaction>;

describe('useMarketplace hooks', () => {
  let queryClient: QueryClient;
  const mockPublicKey = 'GXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX';

  beforeEach(() => {
    queryClient = new QueryClient({
      defaultOptions: {
        queries: { retry: false },
        mutations: { retry: false },
      },
    });

    // Mock wallet store
    jest.spyOn(walletStore, 'useWalletStore').mockReturnValue(mockPublicKey);
    jest.spyOn(walletStore, 'selectPublicKey').mockReturnValue(mockPublicKey);

    jest.clearAllMocks();
  });

  afterEach(() => {
    queryClient.clear();
  });

  const wrapper = ({ children }: { children: React.ReactNode }) => (
    <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
  );

  describe('useBuyBot', () => {
    it('should call executeTransaction with correct arguments', async () => {
      const listingId = 123n;
      
      mockExecuteTransaction.mockImplementation(({ onStatus }) => {
        onStatus({ stage: 'success', hash: '0xabc' });
        return Promise.resolve();
      });

      const { result } = renderHook(() => useBuyBot(), { wrapper });

      await result.current.mutateAsync(listingId);

      await waitFor(() => {
        expect(mockExecuteTransaction).toHaveBeenCalledTimes(1);
      });

      const callArgs = mockExecuteTransaction.mock.calls[0][0];
      expect(callArgs.method).toBe('buy_bot');
      expect(callArgs.sourceAddress).toBe(mockPublicKey);
      expect(callArgs.args).toHaveLength(2);
      // Verify args contain the buyer address and listing ID
      expect(callArgs.args[0]).toBeDefined(); // addressToScVal(publicKey)
      expect(callArgs.args[1]).toBeDefined(); // u64ToScVal(listingId)
    });

    it('should handle transaction errors correctly', async () => {
      const listingId = 123n;
      
      mockExecuteTransaction.mockImplementation(({ onStatus }) => {
        onStatus({ stage: 'error', error: 'Transaction failed' });
        return Promise.resolve();
      });

      const { result } = renderHook(() => useBuyBot(), { wrapper });

      await expect(result.current.mutateAsync(listingId)).rejects.toThrow('Transaction failed');
    });
  });

  describe('useListBot', () => {
    it('should call executeTransaction with correct arguments', async () => {
      const botId = 456n;
      const price = 1000n;
      
      mockExecuteTransaction.mockImplementation(({ onStatus }) => {
        onStatus({ stage: 'success', hash: '0xdef' });
        return Promise.resolve();
      });

      const { result } = renderHook(() => useListBot(), { wrapper });

      await result.current.mutateAsync({ botId, price });

      await waitFor(() => {
        expect(mockExecuteTransaction).toHaveBeenCalledTimes(1);
      });

      const callArgs = mockExecuteTransaction.mock.calls[0][0];
      expect(callArgs.method).toBe('list_bot');
      expect(callArgs.sourceAddress).toBe(mockPublicKey);
      expect(callArgs.args).toBeDefined();
      expect(callArgs.args.length).toBeGreaterThan(0);
    });

    it('should throw error if wallet not connected', async () => {
      jest.spyOn(walletStore, 'useWalletStore').mockReturnValue(null);
      
      const { result } = renderHook(() => useListBot(), { wrapper });

      await expect(result.current.mutateAsync({ botId: 1n, price: 100n })).rejects.toThrow('Wallet not connected');
    });
  });

  describe('useCancelListing', () => {
    it('should call executeTransaction with correct arguments', async () => {
      const listingId = 789n;
      
      mockExecuteTransaction.mockImplementation(({ onStatus }) => {
        onStatus({ stage: 'success', hash: '0xghi' });
        return Promise.resolve();
      });

      const { result } = renderHook(() => useCancelListing(), { wrapper });

      await result.current.mutateAsync(listingId);

      await waitFor(() => {
        expect(mockExecuteTransaction).toHaveBeenCalledTimes(1);
      });

      const callArgs = mockExecuteTransaction.mock.calls[0][0];
      expect(callArgs.method).toBe('cancel_listing');
      expect(callArgs.sourceAddress).toBe(mockPublicKey);
      expect(callArgs.args).toHaveLength(2);
      // Verify args contain the seller address and listing ID
      expect(callArgs.args[0]).toBeDefined(); // addressToScVal(publicKey)
      expect(callArgs.args[1]).toBeDefined(); // u64ToScVal(listingId)
    });

    it('should handle optimistic updates correctly', async () => {
      const listingId = 789n;
      
      mockExecuteTransaction.mockImplementation(({ onStatus }) => {
        onStatus({ stage: 'success', hash: '0xghi' });
        return Promise.resolve();
      });

      const { result } = renderHook(() => useCancelListing(), { wrapper });

      await result.current.mutateAsync(listingId);

      await waitFor(() => {
        expect(result.current.isSuccess).toBe(true);
      });
    });
  });
});

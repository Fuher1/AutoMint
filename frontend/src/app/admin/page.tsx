"use client";

import { useQuery } from "@tanstack/react-query";
import { CONTRACT_ADDRESSES } from "@/lib/constants";
import { simulateContractCall, addressToScVal, u64ToScVal, i128ToScVal, u32ToScVal } from "@/lib/stellar";
import { tierToScVal } from "@/lib/contracts";
import { useWalletStore, selectPublicKey } from "@/store/walletStore";
import { TIER_ORDER, type BotTier } from "@/types";
import { AdminOperationForm, type AdminOperation } from "@/components/admin/AdminOperationForm";
import { ErrorState } from "@/components/ui/ErrorState";
import { Skeleton } from "@/components/ui/Skeleton";

/** Read the marketplace admin address so the page can gate itself to the operator (#1419). */
async function fetchMarketplaceAdmin(sourceAddress: string): Promise<string | null> {
  const admin = await simulateContractCall<string>(
    CONTRACT_ADDRESSES.marketplace,
    "admin",
    [],
    sourceAddress,
  );
  return typeof admin === "string" ? admin : null;
}

function requireAddress(value: string | undefined, field: string): string {
  const v = (value ?? "").trim();
  if (!v) throw new Error(`${field} is required.`);
  return v;
}

function requireU64(value: string | undefined, field: string): bigint {
  const v = (value ?? "").trim();
  if (!/^\d+$/.test(v)) throw new Error(`${field} must be a whole number.`);
  return BigInt(v);
}

function requireI128(value: string | undefined): bigint {
  const v = (value ?? "").trim();
  if (!/^\d+$/.test(v)) throw new Error("Amount must be a whole number of base units.");
  return BigInt(v);
}

function requireBps(value: string | undefined): number {
  const n = requireU64(value, "Fee (basis points)");
  if (n > 10_000n) throw new Error("Fee must be between 0 and 10000 basis points.");
  return Number(n);
}

/** Operator actions from the issue list. Each maps to one contract method. */
function buildOperations(): AdminOperation[] {
  return [
    {
      id: "withdraw_fees",
      title: "Withdraw marketplace fees",
      description: "Move accrued fees in a currency to a recipient. Escrowed offer funds cannot be drained.",
      contractId: CONTRACT_ADDRESSES.marketplace,
      method: "withdraw_fees",
      fields: [
        { name: "currency", label: "Currency contract", placeholder: "C..." },
        { name: "to", label: "Recipient", placeholder: "G... or C..." },
        { name: "amount", label: "Amount in base units (no decimals)", placeholder: "0" },
      ],
      submitLabel: "Withdraw fees",
      buildArgs: (v) => [
        addressToScVal(requireAddress(v.currency, "Currency")),
        addressToScVal(requireAddress(v.to, "Recipient")),
        i128ToScVal(requireI128(v.amount)),
      ],
    },
    {
      id: "pause",
      title: "Pause marketplace",
      description: "Stops listings, purchases and offers until unpaused.",
      contractId: CONTRACT_ADDRESSES.marketplace,
      method: "pause",
      fields: [],
      submitLabel: "Pause",
      buildArgs: () => [],
    },
    {
      id: "unpause",
      title: "Unpause marketplace",
      description: "Re-enables marketplace operations.",
      contractId: CONTRACT_ADDRESSES.marketplace,
      method: "unpause",
      fields: [],
      submitLabel: "Unpause",
      buildArgs: () => [],
    },
    {
      id: "set_fee_bps",
      title: "Set marketplace fee",
      description: "Sets the marketplace fee in basis points (100 = 1%).",
      contractId: CONTRACT_ADDRESSES.marketplace,
      method: "set_fee_bps",
      fields: [{ name: "bps", label: "Fee (basis points)", placeholder: "250" }],
      submitLabel: "Set fee",
      buildArgs: (v) => [u32ToScVal(requireBps(v.bps))],
    },
    {
      id: "add_allowed_currency",
      title: "Allow currency",
      description: "Adds a token contract as a currency for listings and offers.",
      contractId: CONTRACT_ADDRESSES.marketplace,
      method: "add_allowed_currency",
      fields: [{ name: "currency", label: "Currency contract", placeholder: "C..." }],
      submitLabel: "Allow currency",
      buildArgs: (v) => [addressToScVal(requireAddress(v.currency, "Currency"))],
    },
    {
      id: "start_new_season",
      title: "Start new season",
      description: "Starts a new leaderboard season. This cannot be undone.",
      contractId: CONTRACT_ADDRESSES.registry,
      method: "start_new_season",
      fields: [],
      submitLabel: "Start new season",
      buildArgs: () => [],
    },
    {
      id: "freeze",
      title: "Freeze accrual for user",
      description: "Stops a user's points accrual and settlement until unfrozen.",
      contractId: CONTRACT_ADDRESSES.accrual,
      method: "freeze",
      fields: [{ name: "user", label: "User address", placeholder: "G..." }],
      submitLabel: "Freeze",
      buildArgs: (v) => [addressToScVal(requireAddress(v.user, "User address"))],
    },
    {
      id: "unfreeze",
      title: "Unfreeze accrual for user",
      description: "Restores a previously frozen user's accrual.",
      contractId: CONTRACT_ADDRESSES.accrual,
      method: "unfreeze",
      fields: [{ name: "user", label: "User address", placeholder: "G..." }],
      submitLabel: "Unfreeze",
      buildArgs: (v) => [addressToScVal(requireAddress(v.user, "User address"))],
    },
    {
      id: "set_tier_cap",
      title: "Set tier cap",
      description: "Sets the maximum supply for a bot tier. Fails if the cap is below the minted supply.",
      contractId: CONTRACT_ADDRESSES.botNft,
      method: "set_tier_cap",
      fields: [
        { name: "tier", label: `Tier (${TIER_ORDER.join(", ")})`, placeholder: "Gold" },
        { name: "cap", label: "Cap", placeholder: "1000" },
      ],
      submitLabel: "Set cap",
      buildArgs: (v) => {
        const tier = (v.tier ?? "").trim() as BotTier;
        if (!TIER_ORDER.includes(tier)) throw new Error(`Tier must be one of ${TIER_ORDER.join(", ")}.`);
        return [tierToScVal(tier), u64ToScVal(requireU64(v.cap, "Cap"))];
      },
    },
  ];
}

export default function AdminPage() {
  const publicKey = useWalletStore(selectPublicKey);

  const adminQuery = useQuery({
    queryKey: ["admin", "marketplace", publicKey],
    queryFn: () => fetchMarketplaceAdmin(publicKey as string),
    enabled: Boolean(publicKey),
    staleTime: 60_000,
  });

  if (!publicKey) {
    return <p className="p-8 text-sm text-muted">Connect the admin wallet to continue.</p>;
  }

  if (adminQuery.isLoading) {
    return <Skeleton className="m-8 h-40" />;
  }

  if (adminQuery.isError) {
    return <ErrorState message="Could not verify admin access." onRetry={() => adminQuery.refetch()} />;
  }

  if (adminQuery.data !== publicKey) {
    return (
      <p className="p-8 text-sm text-muted" data-testid="admin-forbidden">
        This page is only available to the contract admin wallet.
      </p>
    );
  }

  const operations = buildOperations();

  return (
    <main className="mx-auto flex max-w-3xl flex-col gap-4 p-6">
      <header>
        <h1 className="text-xl font-semibold text-text">Contract operations</h1>
        <p className="text-sm text-muted">
          Operator actions. Each one is signed by this wallet and checked by the contract.
        </p>
      </header>
      {operations.map((operation) => (
        <AdminOperationForm key={operation.id} operation={operation} sourceAddress={publicKey} />
      ))}
    </main>
  );
}


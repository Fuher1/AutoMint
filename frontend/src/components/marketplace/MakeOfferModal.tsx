"use client";

import { useEffect, useId, useMemo, useState } from "react";
import dynamic from "next/dynamic";
import clsx from "clsx";
import {
  useMakeOffer,
  useMinListingPrice,
  useTokenDecimals,
  useTokenSymbol,
} from "@/hooks/useMarketplace";
import { toBaseUnits, fromBaseUnits } from "@/lib/format";
import { MAX_OFFER_DURATION_SECS } from "@/lib/contracts";
import type { MarketplaceListing } from "@/types";

const Modal = dynamic(() => import("@/components/ui/Modal"), { ssr: false });

/** Expiry choices in days. Capped below the contract's 30-day limit so clock skew cannot push an offer over it (#1408). */
const EXPIRY_OPTIONS_DAYS = [1, 7, 14, 29] as const;
const SECONDS_PER_DAY = 86_400;
const MAX_AMOUNT_DISPLAY = 100_000_000;

interface MakeOfferModalProps {
  listing: MarketplaceListing;
  isOpen: boolean;
  onClose: () => void;
}

/**
 * Lets a buyer escrow an offer on a bot (#1408). The bot does not need to be
 * listed. The offer is priced in the listing's currency, is rejected by the
 * contract below that currency's minimum, and stays open until the chosen expiry.
 */
export default function MakeOfferModal({ listing, isOpen, onClose }: MakeOfferModalProps) {
  const currency = listing.currency;
  const { data: decimals = 7 } = useTokenDecimals(currency);
  const { data: symbol = "AMT" } = useTokenSymbol(currency);
  const { data: minPrice } = useMinListingPrice(currency);
  const makeOffer = useMakeOffer();

  const [amountInput, setAmountInput] = useState("");
  const [expiryDays, setExpiryDays] = useState<(typeof EXPIRY_OPTIONS_DAYS)[number]>(7);
  const amountId = useId();
  const expiryId = useId();

  useEffect(() => {
    if (isOpen) {
      setAmountInput(fromBaseUnits(listing.price, decimals).toString());
      setExpiryDays(7);
    }
  }, [isOpen, listing.price, decimals]);

  const minDisplay =
    minPrice !== undefined
      ? fromBaseUnits(minPrice, decimals).toLocaleString("en-US", { maximumFractionDigits: decimals })
      : null;

  const validation = useMemo(() => {
    const trimmed = amountInput.trim();
    if (!trimmed) return { isValid: false as const, error: `Enter an offer amount in ${symbol}.` };

    const num = Number(trimmed);
    if (!Number.isFinite(num)) return { isValid: false as const, error: "Offer must be a valid number." };
    if (num <= 0) return { isValid: false as const, error: `Offer must be greater than 0 ${symbol}.` };
    if (num > MAX_AMOUNT_DISPLAY) {
      return { isValid: false as const, error: `Offer cannot exceed ${MAX_AMOUNT_DISPLAY.toLocaleString("en-US")} ${symbol}.` };
    }

    const parts = trimmed.split(".");
    if (parts.length > 1 && (parts[1]?.length ?? 0) > decimals) {
      return { isValid: false as const, error: `Offer cannot exceed ${decimals} decimal places.` };
    }

    const baseUnits = toBaseUnits(trimmed, decimals);
    if (baseUnits <= 0n) return { isValid: false as const, error: "Offer is too small." };
    if (minPrice !== undefined && baseUnits < minPrice) {
      return { isValid: false as const, error: `Offer must be at least ${minDisplay} ${symbol} (marketplace minimum).` };
    }
    return { isValid: true as const, error: null, baseUnits };
  }, [amountInput, decimals, symbol, minPrice, minDisplay]);

  const botLabel = `Bot #${listing.bot_id.toString()}`;

  const submit = () => {
    if (!validation.isValid) return;
    const expiresAt = BigInt(Math.floor(Date.now() / 1000) + expiryDays * SECONDS_PER_DAY);
    if (BigInt(expiryDays * SECONDS_PER_DAY) > MAX_OFFER_DURATION_SECS) return;
    makeOffer.mutate(
      {
        botId: listing.bot_id,
        amount: validation.baseUnits,
        currency,
        expiresAt,
      },
      { onSuccess: () => onClose() },
    );
  };

  return (
    <Modal
      isOpen={isOpen}
      onClose={onClose}
      title={`Make an offer on ${botLabel}`}
      description={`Your ${symbol} is held in escrow until the seller accepts, you cancel, or the offer expires.`}
    >
      <div className="flex flex-col gap-4">
        <div className="flex flex-col gap-1.5">
          <label htmlFor={amountId} className="text-xs uppercase tracking-wider text-muted">
            Offer amount ({symbol})
          </label>
          <input
            id={amountId}
            type="text"
            inputMode="decimal"
            value={amountInput}
            onChange={(e) => setAmountInput(e.target.value)}
            aria-invalid={!validation.isValid}
            aria-describedby={`${amountId}-help`}
            className="rounded-lg border border-liner bg-card-2 px-3 py-2 text-sm text-text"
          />
          <p id={`${amountId}-help`} className={clsx("text-xs", validation.isValid ? "text-muted" : "text-pink")}>
            {validation.isValid
              ? minDisplay
                ? `Minimum ${minDisplay} ${symbol}.`
                : " "
              : validation.error}
          </p>
        </div>

        <div className="flex flex-col gap-1.5">
          <label htmlFor={expiryId} className="text-xs uppercase tracking-wider text-muted">
            Offer expires in
          </label>
          <select
            id={expiryId}
            value={expiryDays}
            onChange={(e) => setExpiryDays(Number(e.target.value) as (typeof EXPIRY_OPTIONS_DAYS)[number])}
            className="rounded-lg border border-liner bg-card-2 px-3 py-2 text-sm text-text"
          >
            {EXPIRY_OPTIONS_DAYS.map((days) => (
              <option key={days} value={days}>
                {days} {days === 1 ? "day" : "days"}
              </option>
            ))}
          </select>
        </div>

        <button
          type="button"
          onClick={submit}
          disabled={!validation.isValid || makeOffer.isPending}
          className={clsx(
            "rounded-xl border px-4 py-2.5 text-sm font-medium transition-all",
            !validation.isValid || makeOffer.isPending
              ? "border-liner bg-card-2 text-muted cursor-not-allowed opacity-50"
              : "border-gold/30 bg-gold/10 text-gold hover:bg-gold/20",
          )}
        >
          {makeOffer.isPending ? "Submitting offer..." : "Submit offer"}
        </button>
      </div>
    </Modal>
  );
}

"use client";

import { useState, type ReactNode } from "react";
import type { xdr } from "@stellar/stellar-sdk";
import { runTxWithToasts } from "@/lib/transaction";

export interface AdminOperation {
  id: string;
  title: string;
  description: string;
  /** Contract name used for the tx, passed through to runTxWithToasts. */
  contractId: string;
  method: string;
  /** Builds the argument list from the form's text inputs. Throws with a user-facing message if invalid. */
  buildArgs: (values: Record<string, string>) => xdr.ScVal[];
  fields: { name: string; label: string; placeholder?: string }[];
  submitLabel: string;
}

interface AdminOperationFormProps {
  operation: AdminOperation;
  sourceAddress: string;
  disabled?: boolean;
  children?: ReactNode;
}

/**
 * One admin operation: a small form that builds the contract arguments and
 * submits through the normal transaction runner (#1419). Every submission is
 * still signed by the connected admin wallet, so the contract remains the
 * authority on who may run it.
 */
export function AdminOperationForm({ operation, sourceAddress, disabled = false }: AdminOperationFormProps) {
  const [values, setValues] = useState<Record<string, string>>({});
  const [error, setError] = useState<string | null>(null);
  const [isSubmitting, setIsSubmitting] = useState(false);

  const submit = async () => {
    setError(null);
    let args: xdr.ScVal[];
    try {
      args = operation.buildArgs(values);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Invalid input.");
      return;
    }
    setIsSubmitting(true);
    try {
      await runTxWithToasts({
        contractId: operation.contractId,
        method: operation.method,
        args,
        sourceAddress,
        id: `admin_${operation.id}`,
        label: operation.title.toLowerCase(),
        successMessage: `${operation.title} submitted.`,
      });
    } catch (e) {
      setError(e instanceof Error ? e.message : "Transaction failed.");
    } finally {
      setIsSubmitting(false);
    }
  };

  return (
    <section
      aria-labelledby={`admin-${operation.id}`}
      data-testid={`admin-op-${operation.id}`}
      className="rounded-xl border border-liner bg-card p-4 flex flex-col gap-3"
    >
      <div>
        <h2 id={`admin-${operation.id}`} className="text-sm font-semibold text-text">
          {operation.title}
        </h2>
        <p className="text-xs text-muted">{operation.description}</p>
      </div>

      {operation.fields.map((field) => (
        <label key={field.name} className="flex flex-col gap-1 text-xs text-muted">
          {field.label}
          <input
            type="text"
            value={values[field.name] ?? ""}
            placeholder={field.placeholder}
            onChange={(e) => setValues((prev) => ({ ...prev, [field.name]: e.target.value }))}
            className="rounded-lg border border-liner bg-card-2 px-3 py-2 text-sm text-text"
          />
        </label>
      ))}

      {error && (
        <p role="alert" className="text-xs text-pink">
          {error}
        </p>
      )}

      <button
        type="button"
        onClick={submit}
        disabled={disabled || isSubmitting}
        className="self-start rounded-xl border border-gold/30 bg-gold/10 px-4 py-2 text-sm font-medium text-gold hover:bg-gold/20 disabled:cursor-not-allowed disabled:opacity-50"
      >
        {isSubmitting ? "Submitting..." : operation.submitLabel}
      </button>
    </section>
  );
}

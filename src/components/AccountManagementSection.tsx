import { FormEvent, useEffect, useState } from "react";
import {
  AccountKind,
  AccountRecord,
  CreateAccountInput,
  UpdateAccountInput,
} from "../ipc";

const ACCOUNT_KINDS: AccountKind[] = ["demo", "paper", "sim", "live", "other"];

export interface AccountManagementSectionProps {
  accounts: AccountRecord[];
  includeArchived: boolean;
  loading: boolean;
  onToggleShowArchived: (checked: boolean) => void;
  onCreateAccount: (input: CreateAccountInput) => Promise<boolean>;
  onUpdateAccount: (input: UpdateAccountInput) => Promise<boolean>;
  onToggleArchive: (account: AccountRecord) => void;
  onDeleteAccount: (accountId: string) => void;
}

export function AccountManagementSection({
  accounts,
  includeArchived,
  loading,
  onToggleShowArchived,
  onCreateAccount,
  onUpdateAccount,
  onToggleArchive,
  onDeleteAccount,
}: AccountManagementSectionProps) {
  const [newAccountId, setNewAccountId] = useState("");
  const [newDisplayName, setNewDisplayName] = useState("");
  const [newAccountKind, setNewAccountKind] = useState<AccountKind>("demo");
  const [newBaseCurrency, setNewBaseCurrency] = useState("USD");
  const [newBroker, setNewBroker] = useState("");

  const [editingAccountId, setEditingAccountId] = useState<string | null>(null);
  const [editDisplayName, setEditDisplayName] = useState("");
  const [editAccountKind, setEditAccountKind] = useState<AccountKind>("demo");
  const [editBaseCurrency, setEditBaseCurrency] = useState("USD");
  const [editBroker, setEditBroker] = useState("");
  const [editNotes, setEditNotes] = useState("");

  useEffect(() => {
    if (
      editingAccountId &&
      !accounts.some((account) => account.accountId === editingAccountId)
    ) {
      setEditingAccountId(null);
    }
  }, [accounts, editingAccountId]);

  async function handleSubmitCreate(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const ok = await onCreateAccount({
      accountId: newAccountId.trim(),
      displayName: newDisplayName.trim(),
      accountKind: newAccountKind,
      baseCurrency: newBaseCurrency.trim().toUpperCase(),
      broker: newBroker.trim() ? newBroker.trim() : null,
    });
    if (ok) {
      setNewAccountId("");
      setNewDisplayName("");
      setNewBroker("");
    }
  }

  function startEditing(account: AccountRecord) {
    setEditingAccountId(account.accountId);
    setEditDisplayName(account.displayName);
    setEditAccountKind(account.accountKind);
    setEditBaseCurrency(account.baseCurrency);
    setEditBroker(account.broker ?? "");
    setEditNotes(account.notes ?? "");
  }

  function cancelEditing() {
    setEditingAccountId(null);
  }

  async function handleSubmitUpdate(
    event: FormEvent<HTMLFormElement>,
    account: AccountRecord,
  ) {
    event.preventDefault();
    const ok = await onUpdateAccount({
      accountId: account.accountId,
      displayName: editDisplayName.trim(),
      accountKind: editAccountKind,
      baseCurrency: editBaseCurrency.trim().toUpperCase(),
      broker: editBroker.trim() ? editBroker.trim() : null,
      isArchived: account.isArchived,
      notes: editNotes.trim() ? editNotes.trim() : null,
    });
    if (ok) {
      setEditingAccountId(null);
    }
  }

  return (
    <section
      id="accounts"
      aria-label="Account management"
      className="panel panel-section"
    >
      <div className="section-header">
        <h2>Accounts</h2>
        <label className="checkbox-label">
          <input
            type="checkbox"
            checked={includeArchived}
            onChange={(event) => onToggleShowArchived(event.target.checked)}
            disabled={loading}
          />
          Show archived
        </label>
      </div>

      <form className="account-form" onSubmit={handleSubmitCreate}>
        <input
          aria-label="Account ID"
          type="text"
          placeholder="Account ID (e.g. DEMO-A)"
          value={newAccountId}
          onChange={(event) => setNewAccountId(event.target.value)}
          required
        />
        <input
          aria-label="Display Name"
          type="text"
          placeholder="Display Name"
          value={newDisplayName}
          onChange={(event) => setNewDisplayName(event.target.value)}
          required
        />
        <select
          aria-label="Account Kind"
          value={newAccountKind}
          onChange={(event) =>
            setNewAccountKind(event.target.value as AccountKind)
          }
        >
          {ACCOUNT_KINDS.map((kind) => (
            <option key={kind} value={kind}>
              {kind}
            </option>
          ))}
        </select>
        <input
          aria-label="Base Currency"
          type="text"
          placeholder="Currency (e.g. USD)"
          value={newBaseCurrency}
          onChange={(event) => setNewBaseCurrency(event.target.value)}
          required
        />
        <input
          aria-label="Broker"
          type="text"
          placeholder="Broker (optional)"
          value={newBroker}
          onChange={(event) => setNewBroker(event.target.value)}
        />
        <button type="submit" className="primary-button" disabled={loading}>
          Add Account
        </button>
      </form>

      {accounts.length === 0 ? (
        <p className="empty-state">
          No accounts stored yet. Add an account to keep fills separated per
          account.
        </p>
      ) : (
        <ul className="account-list">
          {accounts.map((account) => {
            const isEditing = editingAccountId === account.accountId;
            return (
              <li key={account.accountId} className="account-item-block">
                <div className="account-item">
                  <div>
                    <strong>{account.accountId}</strong> — {account.displayName}{" "}
                    <span className="pill">{account.accountKind}</span>{" "}
                    <span className="pill">{account.baseCurrency}</span>
                    {account.isArchived && (
                      <span className="pill pill-muted">archived</span>
                    )}
                    {(account.broker || account.notes) && (
                      <div className="muted-line">
                        {account.broker ? `Broker: ${account.broker}` : ""}
                        {account.broker && account.notes ? " | " : ""}
                        {account.notes ?? ""}
                      </div>
                    )}
                  </div>
                  <div className="item-actions">
                    <button
                      type="button"
                      className="small-button"
                      aria-label={`Edit account ${account.accountId}`}
                      onClick={() =>
                        isEditing ? cancelEditing() : startEditing(account)
                      }
                      disabled={loading}
                    >
                      {isEditing ? "Cancel" : "Edit"}
                    </button>
                    <button
                      type="button"
                      className="small-button"
                      onClick={() => onToggleArchive(account)}
                      disabled={loading}
                    >
                      {account.isArchived ? "Unarchive" : "Archive"}
                    </button>
                    <button
                      type="button"
                      className="small-button small-button-danger"
                      onClick={() => onDeleteAccount(account.accountId)}
                      disabled={loading}
                    >
                      Delete
                    </button>
                  </div>
                </div>

                {isEditing && (
                  <form
                    className="inline-edit-form"
                    aria-label={`Edit account form ${account.accountId}`}
                    onSubmit={(event) => handleSubmitUpdate(event, account)}
                  >
                    <input
                      aria-label="Edit Account Display Name"
                      type="text"
                      placeholder="Display Name"
                      value={editDisplayName}
                      onChange={(event) =>
                        setEditDisplayName(event.target.value)
                      }
                      required
                    />
                    <select
                      aria-label="Edit Account Kind"
                      value={editAccountKind}
                      onChange={(event) =>
                        setEditAccountKind(event.target.value as AccountKind)
                      }
                    >
                      {ACCOUNT_KINDS.map((kind) => (
                        <option key={kind} value={kind}>
                          {kind}
                        </option>
                      ))}
                    </select>
                    <input
                      aria-label="Edit Account Base Currency"
                      type="text"
                      placeholder="Currency"
                      value={editBaseCurrency}
                      onChange={(event) =>
                        setEditBaseCurrency(event.target.value)
                      }
                      required
                    />
                    <input
                      aria-label="Edit Account Broker"
                      type="text"
                      placeholder="Broker (optional)"
                      value={editBroker}
                      onChange={(event) => setEditBroker(event.target.value)}
                    />
                    <input
                      aria-label="Edit Account Notes"
                      type="text"
                      placeholder="Notes (optional)"
                      value={editNotes}
                      onChange={(event) => setEditNotes(event.target.value)}
                    />
                    <div className="item-actions">
                      <button
                        type="submit"
                        className="primary-button"
                        disabled={loading}
                      >
                        Save Account
                      </button>
                      <button
                        type="button"
                        className="small-button"
                        onClick={cancelEditing}
                        disabled={loading}
                      >
                        Cancel Edit
                      </button>
                    </div>
                  </form>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

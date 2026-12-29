'use client';

import React, { useEffect, useId, useRef, useState } from 'react';
import { RefreshCw, Trash2 } from 'lucide-react';
import { useAdeI18n } from '../i18n';
import { isComposingKey } from '../keys';
import { useAdeRuntime } from '../store/adeRuntime';
import { deleteBlocker } from '../store/machineCatalog';
import type { CloudMachineCatalogItem } from '../types';

export function DeleteComputerAction({ machine, onCloseMenu }: {
  machine: CloudMachineCatalogItem;
  onCloseMenu?: () => void;
}) {
  const { t } = useAdeI18n();
  const runtime = useAdeRuntime();
  const reason = deleteBlocker(machine, runtime);
  const hint = useId();
  const role = onCloseMenu ? 'menuitem' : undefined;
  return (
    <>
      <button
        type="button"
        role={role}
        className={onCloseMenu ? 'ade-menu-item ade-menu-item-danger ade-delete-computer' : 'ade-settings-danger-btn'}
        disabled={!!reason}
        aria-describedby={reason ? hint : undefined}
        onClick={() => {
          runtime.requestComputerDeletion(machine);
          onCloseMenu?.();
        }}
      >
        <Trash2 size={14} strokeWidth={1.7} />
        <span>{t('sb.deleteComputerMore')}</span>
      </button>
      {reason && <div className="ade-delete-hint" id={hint}>{t(reason)}</div>}
      {reason === 'sb.permissionsUnavailable' && (
        <button
          type="button"
          role={role}
          className={onCloseMenu ? 'ade-menu-item' : 'ade-btn ade-btn-secondary'}
          onClick={() => {
            onCloseMenu?.();
            void runtime.refreshCloudPermissions().catch(() => runtime.pushNotice(t(reason), 'error'));
          }}
        >
          <RefreshCw size={14} strokeWidth={1.7} />
          <span>{t('sb.retryPermissions')}</span>
        </button>
      )}
    </>
  );
}

export function DeleteComputerDialog() {
  const { userId, deleteTarget } = useAdeRuntime();
  return deleteTarget && (
    <Confirmation key={JSON.stringify([userId, deleteTarget.orgId, deleteTarget.id])} target={deleteTarget} />
  );
}

function Confirmation({ target }: { target: CloudMachineCatalogItem }) {
  const { getIdentity, requestComputerDeletion, confirmComputerDeletion } = useAdeRuntime();
  const { t } = useAdeI18n();
  const [deleting, setDeleting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const title = useId();
  const description = useId();
  const cancel = useRef<HTMLButtonElement>(null);
  const submit = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    const previous = document.activeElement;
    cancel.current?.focus();
    return () => { if (previous instanceof HTMLElement && previous.isConnected) previous.focus(); };
  }, []);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (isComposingKey(e) || (e.key !== 'Escape' && e.key !== 'Tab')) return;
      e.preventDefault();
      e.stopPropagation();
      if (deleting) return;
      if (e.key === 'Escape') requestComputerDeletion(null);
      else (document.activeElement === cancel.current ? submit : cancel).current?.focus();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [deleting, requestComputerDeletion]);

  const confirm = async () => {
    setDeleting(true);
    setError(null);
    try {
      await confirmComputerDeletion();
    } catch (err) {
      setError(err instanceof Error ? err.message : t('dr.deleteMachineFailed'));
    } finally {
      setDeleting(false);
    }
  };

  return (
    <div className="ade-modal-backdrop" onClick={() => !deleting && requestComputerDeletion(null)}>
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={title}
        aria-describedby={description}
        className="ade-confirm-dialog"
        onClick={e => e.stopPropagation()}
      >
        <h3 id={title} className="ade-confirm-title">{t('sb.deleteTitle')}</h3>
        <p id={description} className="ade-confirm-desc">
          {t('sb.deleteDesc', {
            name: [getIdentity(target.id).name || target.name, target.spaceLabel].filter(Boolean).join(' · '),
          })}
        </p>
        {error && <div className="ade-drawer-error-bar" role="alert">{error}</div>}
        <div className="ade-confirm-actions">
          <button ref={cancel} type="button" className="ade-btn ade-btn-secondary"
            disabled={deleting} onClick={() => requestComputerDeletion(null)}>
            {t('cancel')}
          </button>
          <button ref={submit} type="button" className="ade-btn ade-btn-danger"
            disabled={deleting} onClick={() => void confirm()}>
            {deleting ? t('sb.deleting') : t('sb.deleteComputer')}
          </button>
        </div>
      </div>
    </div>
  );
}

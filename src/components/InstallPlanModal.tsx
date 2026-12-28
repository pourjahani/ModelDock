import { useMemo, useState } from 'react';
import { X } from '@phosphor-icons/react/dist/csr/X';
import { Warning } from '@phosphor-icons/react/dist/csr/Warning';
import { CheckCircle } from '@phosphor-icons/react/dist/csr/CheckCircle';
import { ArrowSquareOut } from '@phosphor-icons/react/dist/csr/ArrowSquareOut';
import { PuzzlePiece } from '@phosphor-icons/react/dist/csr/PuzzlePiece';
import { api } from '../lib/ipc';
import { CompanionSuggestion, InstallPlan, PlanCustomNodeItem, PlanFileItem } from '../lib/types';
import { formatBytes, verdictBadgeClass } from '../lib/format';

interface Props {
  plan: InstallPlan;
  onClose: () => void;
  onConfirm: (plan: InstallPlan) => void;
  busy?: boolean;
}

function isActionable(c: CompanionSuggestion): boolean {
  return !c.already_installed && (Boolean(c.download_url) || Boolean(c.archive_url));
}

export function InstallPlanModal({ plan, onClose, onConfirm, busy }: Props) {
  const [checkedIds, setCheckedIds] = useState<string[]>(() =>
    (plan.suggested_companions || [])
      .filter((c) => isActionable(c) && c.selected_by_default)
      .map((c) => c.id),
  );
  const [ollamaTag, setOllamaTag] = useState<string>(() => plan.ollama_model_tag || '');

  const suggestions = plan.suggested_companions || [];

  const chosenCompanions = useMemo(
    () => suggestions.filter((c) => isActionable(c) && checkedIds.includes(c.id)),
    [suggestions, checkedIds],
  );

  const extraDownloadBytes = useMemo(
    () => chosenCompanions.reduce((acc, c) => acc + (c.download_url ? c.size_bytes : 0), 0),
    [chosenCompanions],
  );

  const totalDownloadBytes = plan.total_download_bytes + extraDownloadBytes;
  const driveFree = plan.compatibility.target_drive_free_gb;
  const dlGb = totalDownloadBytes / 1_073_741_824;
  const freeAfter = driveFree !== null ? driveFree - dlGb : null;
  const anyGatedSelected = plan.gated || chosenCompanions.some((c) => c.gated);

  const toggleId = (id: string) => {
    setCheckedIds((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id],
    );
  };

  const selectRequiredOnly = () => {
    setCheckedIds(
      suggestions
        .filter((c) => isActionable(c) && (c.requirement === 'required' || c.requirement === 'recommended'))
        .map((c) => c.id),
    );
  };

  const selectAll = () => {
    setCheckedIds(suggestions.filter(isActionable).map((c) => c.id));
  };

  const selectNone = () => setCheckedIds([]);

  const handleConfirm = () => {
    const extraFiles: PlanFileItem[] = [];
    const extraNodes: PlanCustomNodeItem[] = [];

    for (const c of chosenCompanions) {
      if (c.download_url && c.canonical_dest && c.file_name && c.repo_id && c.rel_path) {
        const dup =
          plan.files.some((f) => f.file_name.toLowerCase() === c.file_name!.toLowerCase()) ||
          extraFiles.some((f) => f.file_name.toLowerCase() === c.file_name!.toLowerCase());
        if (!dup) {
          extraFiles.push({
            repo_id: c.repo_id,
            rel_path: c.rel_path,
            file_name: c.file_name,
            download_url: c.download_url,
            size_bytes: c.size_bytes,
            sha256: c.sha256,
            canonical_dest: c.canonical_dest,
            link_dest: c.link_dest,
            comfy_subdir: c.comfy_subdir,
            format: c.format,
            is_pickle_risk: c.is_pickle_risk,
            reused_existing_path: null,
            skip_download: false,
          });
        }
      } else if (c.archive_url && c.github_url) {
        const dupNode =
          plan.custom_nodes.some((n) => n.name.toLowerCase() === c.name.toLowerCase()) ||
          extraNodes.some((n) => n.name.toLowerCase() === c.name.toLowerCase());
        if (!dupNode) {
          extraNodes.push({
            name: c.name,
            github_url: c.github_url,
            archive_url: c.archive_url,
            dest_dir: c.link_dest || '',
            already_installed: false,
            install_requirements: true,
          });
        }
      }
    }

    const mergedPlan: InstallPlan = {
      ...plan,
      gated: anyGatedSelected,
      total_download_bytes: totalDownloadBytes,
      ollama_model_tag: plan.target_app === 'ollama' ? (ollamaTag.trim() || plan.ollama_model_tag) : plan.ollama_model_tag,
      files: [...plan.files, ...extraFiles],
      custom_nodes: [...plan.custom_nodes, ...extraNodes],
      suggested_companions: suggestions.map((s) => ({
        ...s,
        enabled: checkedIds.includes(s.id),
      })),
    };

    onConfirm(mergedPlan);
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4"
      style={{ background: 'var(--scrim)' }}
      onClick={onClose}
    >
      <div
        className="flat-card w-full max-w-2xl max-h-[88vh] flex flex-col overflow-hidden fade-in"
        onClick={(e) => e.stopPropagation()}
      >
        <div
          className="px-5 py-3.5 flex items-center justify-between gap-3"
          style={{ borderBottom: '1px solid var(--border-hairline)' }}
        >
          <div className="min-w-0">
            <h2 className="text-sm font-semibold" style={{ color: 'var(--text-primary)' }}>
              Review Pre-Install Plan
            </h2>
            <p className="text-xs font-mono-tech truncate mt-0.5" style={{ color: 'var(--text-muted)' }}>
              {plan.title}
            </p>
          </div>
          <button onClick={onClose} className="btn-secondary p-1.5" aria-label="Close modal">
            <X size={15} weight="bold" />
          </button>
        </div>

        <div className="p-5 space-y-4 overflow-y-auto text-xs">
          <div className="flex flex-wrap items-center gap-2">
            <span className={`${verdictBadgeClass(plan.compatibility.verdict)} px-2 py-0.5 rounded-full`}>
              {plan.compatibility.verdict_label} (~{plan.compatibility.estimated_vram_gb.toFixed(1)} GB VRAM)
            </span>
            <span className="badge-info px-2 py-0.5 rounded-full">
              Link Mode: {plan.link_mode}
            </span>
            {anyGatedSelected ? (
              <span className="badge-err px-2 py-0.5 rounded-full">Gated File(s) Included</span>
            ) : (
              <span className="badge-ok px-2 py-0.5 rounded-full">Public / Direct</span>
            )}
            {plan.base_model && (
              <span className="badge-neutral px-2 py-0.5 rounded-full font-mono-tech">
                Base: {plan.base_model}
              </span>
            )}
            {plan.lora_subfolder && (
              <span className="badge-neutral px-2 py-0.5 rounded-full font-mono-tech">
                loras/{plan.lora_subfolder}/
              </span>
            )}
          </div>

          {plan.trigger_words && plan.trigger_words.length > 0 && (
            <div
              className="p-3 rounded-md space-y-1.5"
              style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}
            >
              <div className="uppercase tracking-wider font-semibold" style={{ color: 'var(--text-muted)' }}>
                LoRA Trigger Words (Saved to Library)
              </div>
              <div className="flex flex-wrap gap-1.5">
                {plan.trigger_words.map((tw) => (
                  <span key={tw} className="badge-info px-2 py-0.5 rounded-full font-mono-tech text-[11px]">
                    {tw}
                  </span>
                ))}
              </div>
            </div>
          )}

          {plan.target_app === 'ollama' && (
            <div
              className="p-3 rounded-md space-y-1.5"
              style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}
            >
              <label className="font-semibold block" style={{ color: 'var(--text-primary)' }}>
                Ollama Model Tag (auto-imported via Modelfile after download)
              </label>
              <input
                value={ollamaTag}
                onChange={(e) => setOllamaTag(e.target.value)}
                placeholder="e.g. qwen3-8b-q4"
                className="w-full input-box px-3 py-1.5 font-mono-tech text-xs"
              />
            </div>
          )}

          {plan.warnings.length > 0 && (
            <div className="space-y-1.5">
              {plan.warnings.map((w, i) => (
                <div
                  key={i}
                  className="badge-warn px-3 py-2 rounded-md flex items-start gap-2 leading-relaxed"
                >
                  <Warning size={14} weight="bold" className="shrink-0 mt-0.5" />
                  <span>{w}</span>
                </div>
              ))}
              {plan.gated && plan.license_url && (
                <button
                  onClick={() => void api.openExternalUrl(plan.license_url!).catch(() => {})}
                  className="btn-secondary px-2.5 py-1 text-xs inline-flex items-center gap-1.5"
                >
                  <ArrowSquareOut size={13} weight="bold" />
                  Open License Page on Hugging Face
                </button>
              )}
            </div>
          )}

          {/* SUGGESTED EXTRA REQUIREMENTS */}
          {suggestions.length > 0 && (
            <div className="space-y-2">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="uppercase tracking-wider font-semibold flex items-center gap-1.5" style={{ color: 'var(--text-primary)' }}>
                  <PuzzlePiece size={14} weight="bold" />
                  Suggested Extra Requirements ({suggestions.length})
                </div>
                <div className="flex items-center gap-1.5">
                  <button onClick={selectRequiredOnly} className="btn-secondary px-2 py-0.5 text-[11px]">
                    Required + Rec
                  </button>
                  <button onClick={selectAll} className="btn-secondary px-2 py-0.5 text-[11px]">
                    All
                  </button>
                  <button onClick={selectNone} className="btn-secondary px-2 py-0.5 text-[11px]">
                    Model Only
                  </button>
                </div>
              </div>
              <div
                className="rounded-md overflow-hidden"
                style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}
              >
                {suggestions.map((c, idx) => {
                  const actionable = isActionable(c);
                  const checked = actionable && checkedIds.includes(c.id);
                  return (
                    <div
                      key={c.id}
                      className="px-3 py-2.5 flex items-start justify-between gap-3"
                      style={idx > 0 ? { borderTop: '1px solid var(--border-hairline)' } : undefined}
                    >
                      <div className="flex items-start gap-2.5 min-w-0">
                        <input
                          type="checkbox"
                          className="mt-0.5 shrink-0"
                          checked={checked}
                          disabled={!actionable}
                          onChange={() => actionable && toggleId(c.id)}
                        />
                        <div className="min-w-0 space-y-1">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span className="badge-info px-1.5 py-0.2 rounded text-[11px] font-medium">
                              {c.role}
                            </span>
                            <span
                              className={`${
                                c.requirement === 'required'
                                  ? 'badge-warn'
                                  : c.requirement === 'recommended'
                                    ? 'badge-neutral'
                                    : 'badge-neutral'
                              } px-1.5 py-0.2 rounded text-[11px]`}
                            >
                              {c.requirement}
                            </span>
                            {c.gated && !c.already_installed && (
                              <span className="badge-err px-1.5 py-0.2 rounded text-[11px]">
                                Gated (HF Token)
                              </span>
                            )}
                            <span className="font-medium" style={{ color: 'var(--text-primary)' }}>
                              {c.name}
                            </span>
                          </div>
                          <div className="leading-relaxed" style={{ color: 'var(--text-muted)' }}>
                            {c.reason}
                          </div>
                          {c.repo_id && c.rel_path && (
                            <div className="font-mono-tech text-[11px] truncate" style={{ color: 'var(--text-muted)' }}>
                              {c.repo_id} / {c.rel_path}
                            </div>
                          )}
                          {c.gated && !c.already_installed && c.license_url && (
                            <button
                              onClick={() => void api.openExternalUrl(c.license_url!).catch(() => {})}
                              className="underline cursor-pointer text-[11px] inline-flex items-center gap-1"
                              style={{ color: 'var(--info-fg)' }}
                            >
                              <ArrowSquareOut size={11} weight="bold" />
                              Accept license on Hugging Face
                            </button>
                          )}
                          {!actionable && !c.already_installed && c.license_url && (
                            <button
                              onClick={() => void api.openExternalUrl(c.license_url!).catch(() => {})}
                              className="underline cursor-pointer text-[11px] inline-flex items-center gap-1"
                              style={{ color: 'var(--info-fg)' }}
                            >
                              <ArrowSquareOut size={11} weight="bold" />
                              Open model README
                            </button>
                          )}
                        </div>
                      </div>
                      <div className="shrink-0 text-right">
                        {c.already_installed ? (
                          <span className="badge-ok px-2 py-0.5 rounded-full inline-flex items-center gap-1 whitespace-nowrap">
                            <CheckCircle size={12} weight="bold" /> Installed
                          </span>
                        ) : c.download_url ? (
                          <span className="font-mono-tech whitespace-nowrap">{formatBytes(c.size_bytes)}</span>
                        ) : c.archive_url ? (
                          <span className="badge-neutral px-2 py-0.5 rounded-full whitespace-nowrap">ZIP Node</span>
                        ) : (
                          <span className="badge-warn px-2 py-0.5 rounded-full whitespace-nowrap">Manual</span>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          )}

          <div className="space-y-1.5">
            <div className="uppercase tracking-wider font-semibold" style={{ color: 'var(--text-muted)' }}>
              Selected Model Files ({plan.files.length})
            </div>
            <div
              className="rounded-md overflow-hidden"
              style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}
            >
              {plan.files.length === 0 ? (
                <div className="p-3" style={{ color: 'var(--text-muted)' }}>
                  No weight files selected for download.
                </div>
              ) : (
                plan.files.map((f, idx) => (
                  <div
                    key={idx}
                    className="px-3 py-2.5 flex items-center justify-between gap-3"
                    style={idx > 0 ? { borderTop: '1px solid var(--border-hairline)' } : undefined}
                  >
                    <div className="min-w-0">
                      <div className="font-mono-tech truncate flex items-center gap-1.5" style={{ color: 'var(--text-primary)' }}>
                        <span>{f.file_name}</span>
                        {f.is_pickle_risk && (
                          <span className="badge-err px-1.5 py-0.2 rounded text-[11px]">Pickle Risk</span>
                        )}
                      </div>
                      <div className="truncate mt-0.5" style={{ color: 'var(--text-muted)' }}>
                        {f.skip_download
                          ? `Reused existing: ${f.reused_existing_path}`
                          : f.link_dest
                            ? `-> ${f.link_dest}`
                            : `-> ${f.canonical_dest}`}
                      </div>
                    </div>
                    <div className="shrink-0">
                      {f.skip_download ? (
                        <span className="badge-ok px-2 py-0.5 rounded-full inline-flex items-center gap-1">
                          <CheckCircle size={12} weight="bold" /> Reused
                        </span>
                      ) : (
                        <span className="font-mono-tech">{formatBytes(f.size_bytes)}</span>
                      )}
                    </div>
                  </div>
                ))
              )}
            </div>
          </div>

          {plan.custom_nodes.length > 0 && (
            <div className="space-y-1.5">
              <div className="uppercase tracking-wider font-semibold" style={{ color: 'var(--text-muted)' }}>
                ComfyUI Custom Nodes
              </div>
              <div
                className="rounded-md overflow-hidden"
                style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}
              >
                {plan.custom_nodes.map((n, idx) => (
                  <div
                    key={idx}
                    className="px-3 py-2.5 flex items-center justify-between gap-3"
                    style={idx > 0 ? { borderTop: '1px solid var(--border-hairline)' } : undefined}
                  >
                    <div className="min-w-0">
                      <div className="font-mono-tech font-medium" style={{ color: 'var(--text-primary)' }}>
                        {n.name}
                      </div>
                      <div className="truncate" style={{ color: 'var(--text-muted)' }}>
                        {n.github_url}
                      </div>
                    </div>
                    {n.already_installed ? (
                      <span className="badge-ok px-2 py-0.5 rounded-full shrink-0">Already Installed</span>
                    ) : (
                      <span className="badge-info px-2 py-0.5 rounded-full shrink-0">Will Install ZIP</span>
                    )}
                  </div>
                ))}
              </div>
            </div>
          )}

          {plan.python_packages.length > 0 && (
            <div className="space-y-1.5">
              <div className="uppercase tracking-wider font-semibold" style={{ color: 'var(--text-muted)' }}>
                Isolated Venv Packages ({plan.venv_profile || 'managed'})
              </div>
              <div
                className="p-3 rounded-md font-mono-tech leading-relaxed"
                style={{
                  border: '1px solid var(--border-hairline)',
                  background: 'var(--bg-canvas)',
                  color: 'var(--text-muted)',
                }}
              >
                {plan.python_packages.join(', ')}
              </div>
            </div>
          )}
        </div>

        <div
          className="px-5 py-3.5 flex flex-wrap items-center justify-between gap-3"
          style={{ borderTop: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}
        >
          <div className="text-xs font-mono-tech" style={{ color: freeAfter !== null && freeAfter < 3 ? 'var(--err-fg)' : 'var(--text-muted)' }}>
            Total Download: {formatBytes(totalDownloadBytes)}
            {chosenCompanions.length > 0 ? ` (+${chosenCompanions.length} extra)` : ''}
            {plan.reused_bytes > 0 ? ` · Reused: ${formatBytes(plan.reused_bytes)}` : ''}
            {freeAfter !== null ? ` · Free after: ${freeAfter.toFixed(1)} GB` : ''}
          </div>
          <div className="flex items-center gap-2">
            <button onClick={onClose} className="btn-secondary px-3 py-1.5 text-xs">
              Cancel
            </button>
            <button
              onClick={handleConfirm}
              disabled={busy}
              className="btn-primary px-4 py-1.5 text-xs font-medium"
            >
              {busy
                ? 'Starting...'
                : chosenCompanions.length > 0
                  ? `Install Model + ${chosenCompanions.length} Extra`
                  : 'Confirm & Start Install'}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

import { FitVerdict } from './types';

export function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let val = bytes;
  let i = 0;
  while (val >= 1024 && i < units.length - 1) {
    val /= 1024;
    i += 1;
  }
  return `${val >= 10 || i === 0 ? val.toFixed(1) : val.toFixed(2)} ${units[i]}`;
}

export function formatSpeed(bps: number): string {
  if (!bps || bps <= 0) return '0 MB/s';
  return `${(bps / (1024 * 1024)).toFixed(1)} MB/s`;
}

export function formatEta(remainingBytes: number, bps: number): string {
  if (!bps || bps <= 0 || remainingBytes <= 0) return '--';
  const secs = Math.ceil(remainingBytes / bps);
  if (secs < 60) return `${secs}s`;
  const m = Math.floor(secs / 60);
  const s = secs % 60;
  return `${m}m ${s}s`;
}

export function verdictBadgeClass(v: FitVerdict): string {
  switch (v) {
    case 'fits_gpu':
      return 'badge-ok';
    case 'tight_offload':
      return 'badge-warn';
    case 'exceeds_vram':
    case 'cpu_only':
      return 'badge-err';
    default:
      return 'badge-neutral';
  }
}

export function statusBadgeClass(status: string): string {
  switch (status) {
    case 'completed':
    case 'verified':
      return 'badge-ok';
    case 'downloading':
    case 'verifying':
    case 'queued':
      return 'badge-info';
    case 'paused':
      return 'badge-warn';
    case 'failed':
      return 'badge-err';
    default:
      return 'badge-neutral';
  }
}

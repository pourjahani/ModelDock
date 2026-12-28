import { useState } from 'react';
import { CaretLeft } from '@phosphor-icons/react/dist/csr/CaretLeft';
import { CaretRight } from '@phosphor-icons/react/dist/csr/CaretRight';
import { Image as ImageIcon } from '@phosphor-icons/react/dist/csr/Image';

interface Props {
  urls: string[];
  alt: string;
  compactSquare?: boolean;
}

/**
 * Lazy single-image conveyor for search cards.
 * Strictly renders and loads ONLY ONE image (the current index) at a time.
 * Additional images are never mounted or requested until the user clicks Next/Prev.
 */
export function SearchThumbnailConveyor({ urls, alt, compactSquare = false }: Props) {
  const [index, setIndex] = useState(0);
  const [loadedMap, setLoadedMap] = useState<Record<number, boolean>>({});
  const [failedMap, setFailedMap] = useState<Record<number, boolean>>({});

  if (!urls || urls.length === 0) {
    return (
      <div
        className={`relative overflow-hidden rounded-md flex flex-col items-center justify-center gap-1 text-[11px] shrink-0 ${
          compactSquare ? 'w-full sm:w-[124px] xl:w-[144px] aspect-square' : 'w-full'
        }`}
        style={{
          aspectRatio: compactSquare ? undefined : '16 / 10',
          background: 'var(--bg-canvas)',
          border: '1px solid var(--border-hairline)',
          color: 'var(--text-muted)',
        }}
      >
        <ImageIcon size={20} />
        <span>No preview</span>
      </div>
    );
  }

  const safeIdx = ((index % urls.length) + urls.length) % urls.length;
  const currentUrl = urls[safeIdx];
  const isFailed = Boolean(failedMap[safeIdx]);
  const isLoaded = Boolean(loadedMap[safeIdx]);
  const multi = urls.length > 1;

  const go = (delta: number, e: React.MouseEvent) => {
    e.stopPropagation();
    setIndex((prev) => ((prev + delta) % urls.length + urls.length) % urls.length);
  };

  return (
    <div
      className={`relative overflow-hidden rounded-md select-none shrink-0 ${
        compactSquare ? 'w-full sm:w-[124px] sm:h-[124px] xl:w-[144px] xl:h-[144px] aspect-square' : 'w-full'
      }`}
      style={{
        aspectRatio: compactSquare ? undefined : '16 / 10',
        background: 'var(--bg-canvas)',
        border: '1px solid var(--border-hairline)',
      }}
    >
      {!isFailed ? (
        <>
          {!isLoaded && (
            <div
              className="absolute inset-0 flex items-center justify-center text-[11px] font-mono-tech"
              style={{ color: 'var(--text-muted)' }}
            >
              {safeIdx + 1}/{urls.length}
            </div>
          )}
          <img
            key={currentUrl}
            src={currentUrl}
            alt={alt}
            loading="lazy"
            decoding="async"
            referrerPolicy="no-referrer"
            onLoad={() => setLoadedMap((m) => ({ ...m, [safeIdx]: true }))}
            onError={() => setFailedMap((m) => ({ ...m, [safeIdx]: true }))}
            className="w-full h-full object-cover transition-opacity duration-200"
            style={{ opacity: isLoaded ? 1 : 0 }}
          />
        </>
      ) : (
        <div
          className="absolute inset-0 flex flex-col items-center justify-center gap-1 text-[11px]"
          style={{ color: 'var(--text-muted)' }}
        >
          <ImageIcon size={20} />
          <span>No preview</span>
        </div>
      )}

      {multi && (
        <>
          <button
            type="button"
            onClick={(e) => go(-1, e)}
            aria-label="Previous preview image"
            className="absolute left-1.5 top-1/2 -translate-y-1/2 w-6 h-6 rounded-full flex items-center justify-center cursor-pointer transition"
            style={{
              background: 'rgba(18, 18, 17, 0.76)',
              color: '#f2f1ed',
              border: '1px solid rgba(255,255,255,0.18)',
            }}
          >
            <CaretLeft size={12} weight="bold" />
          </button>
          <button
            type="button"
            onClick={(e) => go(1, e)}
            aria-label="Next preview image"
            className="absolute right-1.5 top-1/2 -translate-y-1/2 w-6 h-6 rounded-full flex items-center justify-center cursor-pointer transition"
            style={{
              background: 'rgba(18, 18, 17, 0.76)',
              color: '#f2f1ed',
              border: '1px solid rgba(255,255,255,0.18)',
            }}
          >
            <CaretRight size={12} weight="bold" />
          </button>
          <div
            className="absolute right-1.5 bottom-1.5 px-1.5 py-0.5 rounded font-mono-tech text-[10px]"
            style={{
              background: 'rgba(18, 18, 17, 0.78)',
              color: '#f2f1ed',
              border: '1px solid rgba(255,255,255,0.15)',
            }}
          >
            {safeIdx + 1}/{urls.length}
          </div>
        </>
      )}
    </div>
  );
}

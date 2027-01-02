import { useEffect, useRef, useState, type RefObject } from 'react';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { api } from '@/lib/ipc';

export type ComposerDropSelection = {
  kind: 'file' | 'directory';
  path: string;
};

/**
 * Native Tauri drag-and-drop for the visible composer only.
 * Coordinates arrive in physical pixels relative to the webview; hit-testing
 * uses CSS pixels from getBoundingClientRect().
 */
export function useComposerDrop({
  targetRef,
  enabled,
  identity,
  onSelect,
  onNotice,
}: {
  targetRef: RefObject<HTMLElement | null>;
  enabled: boolean;
  identity: string;
  onSelect: (selection: ComposerDropSelection) => void;
  onNotice: (message: string) => void;
}) {
  const [active, setActive] = useState(false);
  const [message, setMessage] = useState('');
  const enabledRef = useRef(enabled);
  const identityRef = useRef(identity);
  const onSelectRef = useRef(onSelect);
  const onNoticeRef = useRef(onNotice);
  const dragPathsRef = useRef<string[]>([]);
  const dropToken = useRef(0);
  enabledRef.current = enabled;
  identityRef.current = identity;
  onSelectRef.current = onSelect;
  onNoticeRef.current = onNotice;

  const hitTest = (position: { x: number; y: number }) => {
    const target = targetRef.current;
    if (!target || document.visibilityState !== 'visible') return false;
    if (target.getClientRects().length === 0) return false;
    const rect = target.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return false;
    const scale = window.devicePixelRatio || 1;
    const x = position.x / scale;
    const y = position.y / scale;
    return x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom;
  };

  // Any change of session, visibility/enabled state, or unmount invalidates a
  // pending async path check from an earlier drop.
  useEffect(() => {
    dropToken.current += 1;
    dragPathsRef.current = [];
    setActive(false);
    setMessage('');
  }, [enabled, identity]);

  useEffect(() => {
    if (!enabled) return;
    let disposed = false;
    let unlisten: (() => void) | null = null;

    const clearVisual = () => {
      setActive(false);
      setMessage('');
    };
    const cancelPending = () => {
      dropToken.current += 1;
      dragPathsRef.current = [];
      clearVisual();
    };
    const onBlur = () => cancelPending();
    const onVisibility = () => {
      if (document.visibilityState === 'hidden') cancelPending();
    };
    window.addEventListener('blur', onBlur);
    document.addEventListener('visibilitychange', onVisibility);

    void getCurrentWebview()
      .onDragDropEvent((event) => {
        if (disposed) return;
        const payload = event.payload;
        if (payload.type === 'leave') {
          dragPathsRef.current = [];
          clearVisual();
          return;
        }
        if (payload.type === 'enter' || payload.type === 'over') {
          if (!enabledRef.current) return;
          const hit = hitTest(payload.position);
          if (payload.type === 'enter') {
            dragPathsRef.current = payload.paths;
          }
          if (!hit) {
            clearVisual();
            return;
          }
          const count = dragPathsRef.current.length;
          setActive(true);
          setMessage(
            count === 1
              ? '松开以添加本机文件或目录（只读）'
              : '一次只能拖入一个本机文件或目录'
          );
          return;
        }
        if (payload.type === 'drop') {
          const hit = hitTest(payload.position);
          const paths = payload.paths;
          dragPathsRef.current = [];
          clearVisual();
          if (!enabledRef.current || !hit) return;
          if (paths.length !== 1) {
            onNoticeRef.current('一次只能拖入一个本机文件或目录，未更改当前选择');
            return;
          }
          const path = paths[0];
          if (typeof path !== 'string' || !path) return;
          const expectedIdentity = identityRef.current;
          const token = ++dropToken.current;
          void api
            .inspectDroppedPath(path)
            .then((kind) => {
              if (disposed || token !== dropToken.current) return;
              if (!enabledRef.current || identityRef.current !== expectedIdentity) return;
              onSelectRef.current({ kind, path });
            })
            .catch((error) => {
              if (disposed || token !== dropToken.current) return;
              if (!enabledRef.current || identityRef.current !== expectedIdentity) return;
              onNoticeRef.current(`无法添加拖入项：${String(error)}`);
            });
        }
      })
      .then((off) => {
        if (disposed) off();
        else unlisten = off;
      })
      .catch(() => {
        // Non-Tauri environments (browser preview/tests) have no drag-drop bridge.
      });

    return () => {
      disposed = true;
      dropToken.current += 1;
      unlisten?.();
      window.removeEventListener('blur', onBlur);
      document.removeEventListener('visibilitychange', onVisibility);
      dragPathsRef.current = [];
      setActive(false);
      setMessage('');
    };
  }, [enabled, targetRef]);

  return { active, message };
}

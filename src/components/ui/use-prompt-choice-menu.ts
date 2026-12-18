import { useLayoutEffect, useRef, type RefObject } from 'react';

export function usePromptChoiceMenu(
  rootRef: RefObject<HTMLDivElement | null>,
  open: 'model' | 'effort' | null,
  itemCount: number,
  heightLimit = 320,
) {
  const choiceMenuRef = useRef<HTMLDivElement>(null);
  const modelButtonRef = useRef<HTMLButtonElement>(null);
  const effortButtonRef = useRef<HTMLButtonElement>(null);

  // 保持在输入区内，沿用外部点击和焦点处理。用按钮相对根节点的坐标，
  // 避免输入区增高或模型名变宽后，菜单仍停在整块输入框的左上角。
  useLayoutEffect(() => {
    if (open !== 'model' && open !== 'effort') return;
    const root = rootRef.current;
    const menu = choiceMenuRef.current;
    const button = open === 'model' ? modelButtonRef.current : effortButtonRef.current;
    if (!root || !menu || !button) return;
    const place = () => {
      const bar = root.getBoundingClientRect();
      const anchor = button.getBoundingClientRect();
      if (!bar.width || !anchor.width) return;
      const gap = 6;
      const above = anchor.top - gap - 8;
      const below = window.innerHeight - anchor.bottom - gap - 8;
      const down = above < Math.min(menu.scrollHeight, heightLimit) && below > above;
      const maxLeft = Math.max(0, bar.width - menu.offsetWidth);
      menu.style.left = Math.min(maxLeft, Math.max(0, anchor.left - bar.left)) + 'px';
      menu.style.bottom = down ? 'auto' : bar.bottom - anchor.top + gap + 'px';
      menu.style.top = down ? anchor.bottom - bar.top + gap + 'px' : 'auto';
      menu.style.maxHeight = Math.max(0, Math.min(heightLimit, down ? below : above)) + 'px';
      menu.style.setProperty('--menu-align', down ? 'flex-start' : 'flex-end');
      menu.style.transformOrigin = down ? 'top left' : 'bottom left';
    };
    place();
    const observer = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(place);
    observer?.observe(root);
    observer?.observe(button);
    observer?.observe(menu);
    if (modelButtonRef.current && open === 'effort') observer?.observe(modelButtonRef.current);
    window.addEventListener('resize', place);
    return () => {
      observer?.disconnect();
      window.removeEventListener('resize', place);
    };
  }, [rootRef, open, itemCount, heightLimit]);

  return { choiceMenuRef, modelButtonRef, effortButtonRef };
}

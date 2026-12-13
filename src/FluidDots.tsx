import { forwardRef, useEffect, useImperativeHandle, useRef } from 'react';

const SPACING = 22;
const INFLUENCE_RADIUS = 120;

export type FluidDotsHandle = {
  move: (x: number, y: number) => void;
  leave: () => void;
};

type PointerController = FluidDotsHandle;
const idleController: PointerController = { move: () => {}, leave: () => {} };

const FluidDots = forwardRef<FluidDotsHandle>(function FluidDots(_props, ref) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const controllerRef = useRef<PointerController>(idleController);

  useImperativeHandle(ref, () => ({
    move: (x, y) => controllerRef.current.move(x, y),
    leave: () => controllerRef.current.leave(),
  }), []);

  useEffect(() => {
    const canvas = canvasRef.current;
    const host = canvas?.parentElement;
    const context = canvas?.getContext('2d');
    if (!canvas || !host || !context) return;

    let width = 0;
    let height = 0;
    let pixelRatio = 1;
    let pointerX = -INFLUENCE_RADIUS * 2;
    let pointerY = -INFLUENCE_RADIUS * 2;
    let targetX = pointerX;
    let targetY = pointerY;
    let strength = 0;
    let targetStrength = 0;
    let frame = 0;
    const reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;

    const draw = () => {
      context.setTransform(pixelRatio, 0, 0, pixelRatio, 0, 0);
      context.clearRect(0, 0, width, height);
      context.shadowBlur = 0;

      for (let y = SPACING / 2; y < height; y += SPACING) {
        for (let x = SPACING / 2; x < width; x += SPACING) {
          const dx = x - pointerX;
          const dy = y - pointerY;
          const distanceSquared = dx * dx + dy * dy;
          const influence = Math.exp(-distanceSquared / (INFLUENCE_RADIUS * INFLUENCE_RADIUS)) * strength;
          const distance = Math.sqrt(distanceSquared) || 1;
          const push = influence * 6;

          context.globalAlpha = 0.18 + influence * 0.38;
          context.fillStyle = influence > 0.24 ? '#b9f4ed' : '#68bfb6';
          context.shadowColor = '#68dbcf';
          context.shadowBlur = influence > 0.25 ? influence * 5 : 0;
          context.beginPath();
          context.arc(x + (dx / distance) * push, y + (dy / distance) * push, 0.8 + influence * 0.6, 0, Math.PI * 2);
          context.fill();
        }
      }

      context.globalAlpha = 1;
      context.shadowBlur = 0;
    };

    const animate = () => {
      frame = 0;
      pointerX += (targetX - pointerX) * 0.2;
      pointerY += (targetY - pointerY) * 0.2;
      strength += (targetStrength - strength) * 0.18;

      const settled = Math.abs(targetX - pointerX) < 0.12
        && Math.abs(targetY - pointerY) < 0.12
        && Math.abs(targetStrength - strength) < 0.005;
      if (settled) {
        pointerX = targetX;
        pointerY = targetY;
        strength = targetStrength;
      }
      draw();
      if (!settled) frame = requestAnimationFrame(animate);
    };

    const schedule = () => {
      if (reduceMotion) {
        pointerX = targetX;
        pointerY = targetY;
        strength = targetStrength;
        draw();
      } else if (!frame) {
        frame = requestAnimationFrame(animate);
      }
    };

    controllerRef.current = {
      move: (x, y) => { targetX = x; targetY = y; targetStrength = 1; schedule(); },
      leave: () => { targetStrength = 0; schedule(); },
    };

    const resize = () => {
      const bounds = host.getBoundingClientRect();
      width = bounds.width;
      height = bounds.height;
      pixelRatio = Math.min(window.devicePixelRatio || 1, 2);
      canvas.width = Math.round(width * pixelRatio);
      canvas.height = Math.round(height * pixelRatio);
      canvas.style.width = `${width}px`;
      canvas.style.height = `${height}px`;
      draw();
    };

    const observer = new ResizeObserver(resize);
    observer.observe(host);
    resize();

    return () => {
      observer.disconnect();
      controllerRef.current = idleController;
      if (frame) cancelAnimationFrame(frame);
    };
  }, []);

  return <canvas ref={canvasRef} className="fluid-dots" aria-hidden="true" />;
});

export default FluidDots;

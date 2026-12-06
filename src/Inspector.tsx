import { useCallback, useEffect, useState } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import type { Band, GraphData, GraphNode } from './graph';
import { defaultBands, eqResponse } from './graph';

type AudioDevice = { id: string; name: string; direction: 'input' | 'output'; state: string; available: boolean };
type Props = { node?: GraphNode; onChange: (id: string, patch: Partial<GraphData>) => void };
const bandNames = ['Low', 'Mid', 'High'];
const formatDb = (value: number) => `${value > 0 ? '+' : ''}${value.toFixed(1)} dB`;

function EqPlot({ bands, bypass }: { bands: Band[]; bypass: boolean }) {
  const width = 352, height = 158;
  const path = Array.from({ length: 177 }, (_, index) => {
    const x = index * 2;
    const freq = 20 * Math.pow(1000, x / width);
    const db = bypass ? 0 : eqResponse(bands, freq);
    return `${index ? 'L' : 'M'}${x} ${Math.max(4, Math.min(height - 4, height / 2 - db * 7)).toFixed(2)}`;
  }).join(' ');
  return <div className="eq-plot"><svg viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="none" role="img" aria-label="Configured EQ frequency response from 20 Hz to 20 kHz">
    {[88, 176, 264].map((x) => <line key={x} x1={x} x2={x} y1="0" y2={height} className="eq-grid" />)}
    <line x1="0" x2={width} y1={height / 2} y2={height / 2} className="eq-grid" />
    <path d={path} className={`eq-curve ${bypass ? 'is-bypassed' : ''}`} />
    {!bypass && bands.map((band, index) => {
      const x = width * Math.log10(band.freq / 20) / 3;
      const y = Math.max(4, Math.min(height - 4, height / 2 - eqResponse(bands, band.freq) * 7));
      return <rect key={index} x={x - 3} y={y - 3} width="6" height="6" className="eq-point" />;
    })}
  </svg></div>;
}

function Slider({ label, value, display, min, max, step = 1, onChange }: { label: string; value: number; display: string; min: number; max: number; step?: number; onChange: (value: number) => void }) {
  return <label className="control-row"><span className="control-head"><span>{label}</span><output>{display}</output></span><input type="range" min={min} max={max} step={step} value={value} onChange={(event) => onChange(Number(event.target.value))} /></label>;
}

export default function Inspector({ node, onChange }: Props) {
  const [activeBand, setActiveBand] = useState(1);
  const [devices, setDevices] = useState<AudioDevice[]>([]);
  const [deviceStatus, setDeviceStatus] = useState('Loading Windows audio devices…');
  const [deviceLoading, setDeviceLoading] = useState(true);
  const refreshDevices = useCallback(() => {
    if (!isTauri()) { setDeviceStatus('Device list is available in the desktop app.'); setDeviceLoading(false); return; }
    setDeviceLoading(true); setDeviceStatus('Loading Windows audio devices…');
    void invoke<AudioDevice[]>('list_audio_devices')
      .then((items) => { setDevices(items); setDeviceStatus(`${items.length} Windows endpoints found`); })
      .catch((error: unknown) => setDeviceStatus(`Could not enumerate devices: ${String(error)}`))
      .finally(() => setDeviceLoading(false));
  }, []);
  useEffect(() => { refreshDevices(); }, [refreshDevices]);
  if (!node) return <aside className="inspector"><div className="inspector-hero"><span className="panel-title">Inspector</span></div><div className="inspector-empty">Select a node to inspect its ports and settings.</div></aside>;
  const { data } = node;
  const isProcessor = ['gain', 'eq', 'mute', 'pan', 'limiter'].includes(data.kind);
  const bands = data.bands ?? defaultBands();
  const band = bands[activeBand];
  const deviceDirection = data.kind === 'microphone' ? 'input' : data.kind === 'system' || data.kind === 'output' ? 'output' : null;
  const deviceChoices = deviceDirection ? devices.filter((device) => device.direction === deviceDirection) : [];
  const setBand = (patch: Partial<Band>) => onChange(node.id, { bands: bands.map((item, index) => index === activeBand ? { ...item, ...patch } : item) });
  return <aside className="inspector" aria-label="Node inspector">
    <div className="inspector-hero"><span className="inspector-number">{String(data.number).padStart(2, '0')}</span><div className="inspector-heading"><strong>{data.label}</strong><span>{data.subtitle}</span></div></div>
    {isProcessor && <div className="inspector-actions"><button className={`toggle ${data.bypass ? 'active' : ''}`} onClick={() => onChange(node.id, { bypass: !data.bypass })} aria-pressed={!!data.bypass}>Bypass: {data.bypass ? 'On' : 'Off'}</button><button className="text-button" onClick={() => onChange(node.id, { bypass: false, ...(data.kind === 'eq' ? { bands: defaultBands() } : {}), ...(data.kind === 'gain' ? { gain: 0 } : {}) })}>Reset</button></div>}
    {data.kind === 'eq' && <section className="inspector-section"><div className="section-label"><span>Filter response</span><span className="accent-pink">20 Hz — 20 kHz</span></div><EqPlot bands={bands} bypass={!!data.bypass} /><div className="band-tabs" role="group" aria-label="EQ band">{bandNames.map((name, index) => <button key={name} className={index === activeBand ? 'active' : ''} onClick={() => setActiveBand(index)} aria-pressed={index === activeBand}>{name}</button>)}</div><Slider label="Frequency" value={band.freq} display={`${band.freq} Hz`} min={40} max={16000} onChange={(freq) => setBand({ freq })} /><Slider label="Gain" value={band.gain} display={formatDb(band.gain)} min={-12} max={12} step={0.1} onChange={(gain) => setBand({ gain })} /><Slider label="Q factor" value={band.q} display={band.q.toFixed(2)} min={0.3} max={8} step={0.05} onChange={(q) => setBand({ q })} /></section>}
    {data.kind === 'gain' && <section className="inspector-section"><div className="section-label"><span>Output gain</span><span>−48 to +12 dB</span></div><Slider label="Level" value={data.gain ?? 0} display={formatDb(data.gain ?? 0)} min={-48} max={12} step={0.5} onChange={(gain) => onChange(node.id, { gain })} /></section>}
    {data.device && <section className="inspector-section"><div className="section-label"><span>Device assignment</span><span>{deviceDirection === 'input' ? 'Input' : 'Output'}</span></div>{deviceDirection ? <div className="device-picker-row"><select className="device-field device-select" aria-label={`${data.label} device`} value={data.deviceId ?? ''} onChange={(event) => { const selected = deviceChoices.find((device) => device.id === event.target.value); onChange(node.id, { deviceId: selected?.id, device: selected ? selected.name : `${data.label} · unassigned` }); }}><option value="">Unassigned</option>{data.deviceId && !deviceChoices.some((device) => device.id === data.deviceId) && <option value={data.deviceId}>Unavailable · {data.device}</option>}{deviceChoices.map((device) => <option key={device.id} value={device.id} disabled={!device.available}>{device.name}{device.available ? '' : ` · ${device.state}`}</option>)}</select><button className="device-refresh" onClick={refreshDevices} disabled={deviceLoading || !isTauri()} title={isTauri() ? 'Refresh Windows audio endpoints' : 'Available in the desktop app'}>Refresh</button></div> : <div className="device-field">{data.device}</div>}<p className="inspector-hint" role="status">{deviceStatus}. {data.kind === 'system' ? 'Loopback capture is not active.' : 'Selecting a device does not start audio capture or playback.'}</p></section>}
    {!data.device && data.kind !== 'gain' && data.kind !== 'eq' && <section className="inspector-section"><div className="section-label">Configuration</div><div className="device-field">{data.kind === 'mapper' ? 'Mono → stereo' : data.kind === 'mixer' ? 'Two stereo inputs' : 'Editor preview'}</div><p className="inspector-hint">This node is available for graph editing. Audio processing is not active.</p></section>}
    <div className="inspector-io"><span>In: {data.kind === 'mixer' ? '2 × stereo' : data.input ?? '—'}</span><span className="io-arrow">→</span><span>Out: {data.output ?? '—'}</span></div>
  </aside>;
}

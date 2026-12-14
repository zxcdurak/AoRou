import { useCallback, useEffect, useId, useRef, useState } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import type { Band, GraphData, GraphNode } from './graph';
import { defaultBands, eqResponse } from './graph';

type AudioDevice = { id: string; name: string; direction: 'input' | 'output'; state: string; available: boolean };
type EndpointAudioFormat = { sampleRate: number; channels: number; bitsPerSample: number; validBitsPerSample: number; blockAlign: number; encoding: 'pcm' | 'ieeeFloat'; channelMask?: number };
type MicrophoneTestResult = EndpointAudioFormat & { packets: number; frames: number; silentPackets: number; discontinuities: number; elapsedMs: number };
type OutputTestResult = EndpointAudioFormat & { framesSubmitted: number; toneHz: number; peakDbfs: number; elapsedMs: number };
type Props = { node?: GraphNode; onChange: (id: string, patch: Partial<GraphData>) => void; engineRunning: boolean };
const bandNames = ['Low', 'Mid', 'High'];
const formatDb = (value: number) => `${value > 0 ? '+' : ''}${value.toFixed(1)} dB`;
const formatEndpointAudio = (format: EndpointAudioFormat) => `${format.sampleRate.toLocaleString()} Hz · ${format.channels} ch · ${format.bitsPerSample}-bit${format.validBitsPerSample !== format.bitsPerSample ? ` (${format.validBitsPerSample} valid)` : ''} ${format.encoding === 'ieeeFloat' ? 'IEEE float' : 'PCM'}`;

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

const deviceStateLabel = (state: string) => ({
  active: 'Available', disabled: 'Disabled', notPresent: 'Not present', unplugged: 'Unplugged',
}[state] ?? 'Unavailable');

function DevicePicker({ node, devices, deviceStatus, deviceLoading, refreshDevices, onChange }: {
  node: GraphNode;
  devices: AudioDevice[];
  deviceStatus: string;
  deviceLoading: boolean;
  refreshDevices: () => void;
  onChange: Props['onChange'];
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [showUnavailable, setShowUnavailable] = useState(false);
  const [captureRunning, setCaptureRunning] = useState(false);
  const [captureResult, setCaptureResult] = useState<MicrophoneTestResult | null>(null);
  const [captureError, setCaptureError] = useState('');
  const [outputRunning, setOutputRunning] = useState(false);
  const [outputResult, setOutputResult] = useState<OutputTestResult | null>(null);
  const [outputError, setOutputError] = useState('');
  const [loopbackRunning, setLoopbackRunning] = useState(false);
  const [loopbackResult, setLoopbackResult] = useState<MicrophoneTestResult | null>(null);
  const [loopbackError, setLoopbackError] = useState('');
  const triggerRef = useRef<HTMLButtonElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const pickerRef = useRef<HTMLDivElement>(null);
  const panelId = useId();
  const { data } = node;
  const direction = data.kind === 'microphone' ? 'input' : 'output';
  const label = direction === 'input' ? 'Input' : 'Output';
  const choices = [...new Map(devices.filter((item) => item.direction === direction).map((item) => [item.id, item])).values()];
  const selected = choices.find((item) => item.id === data.deviceId);
  const byName = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });
  const available = choices.filter((item) => item.available).sort((a, b) => byName.compare(a.name, b.name));
  const unavailable = choices.filter((item) => !item.available).sort((a, b) => byName.compare(a.name, b.name));
  const normalizedQuery = query.trim().toLocaleLowerCase();
  const matches = (item: AudioDevice) => !normalizedQuery || `${item.name} ${item.id}`.toLocaleLowerCase().includes(normalizedQuery);
  const matchingAvailable = available.filter(matches);
  const matchingUnavailable = unavailable.filter(matches);
  const nameCounts = new Map<string, number>();
  choices.forEach((item) => nameCounts.set(item.name.toLocaleLowerCase(), (nameCounts.get(item.name.toLocaleLowerCase()) ?? 0) + 1));
  const idHint = (item: AudioDevice) => {
    if ((nameCounts.get(item.name.toLocaleLowerCase()) ?? 0) < 2 && !item.name.startsWith('Unnamed ')) return null;
    const matchingNames = choices.filter((other) => other.name.toLocaleLowerCase() === item.name.toLocaleLowerCase());
    let length = 8;
    while (length < item.id.length && matchingNames.some((other) => other.id !== item.id && other.id.slice(-length) === item.id.slice(-length))) length += 4;
    return `ID …${item.id.slice(-length)}`;
  };
  const selectedName = selected?.name ?? (data.deviceId ? data.device : 'Unassigned');
  const selectedStatus = !data.deviceId ? 'Not assigned' : selected ? deviceStateLabel(selected.state) : deviceLoading ? 'Checking device…' : deviceStatus ? 'Status unavailable' : 'Missing from Windows';

  useEffect(() => {
    if (open) searchRef.current?.focus();
  }, [open]);
  useEffect(() => {
    if (!open) return;
    const onOutsideClick = (event: PointerEvent) => {
      if (!pickerRef.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener('pointerdown', onOutsideClick);
    return () => document.removeEventListener('pointerdown', onOutsideClick);
  }, [open]);

  const close = () => { setOpen(false); triggerRef.current?.focus(); };
  const runMicrophoneTest = async () => {
    if (!data.deviceId || !selected?.available || !isTauri() || captureRunning) return;
    setCaptureRunning(true);
    setCaptureResult(null);
    setCaptureError('');
    try {
      const result = await invoke<MicrophoneTestResult>('test_microphone', { endpointId: data.deviceId });
      setCaptureResult(result);
    } catch (error) {
      setCaptureError(String(error));
    } finally {
      setCaptureRunning(false);
    }
  };
  const runOutputTest = async () => {
    if (!data.deviceId || !selected?.available || !isTauri() || outputRunning) return;
    setOutputRunning(true);
    setOutputResult(null);
    setOutputError('');
    try {
      const result = await invoke<OutputTestResult>('test_audio_output', { endpointId: data.deviceId });
      setOutputResult(result);
    } catch (error) {
      setOutputError(String(error));
    } finally {
      setOutputRunning(false);
    }
  };
  const runLoopbackTest = async () => {
    if (!data.deviceId || !selected?.available || !isTauri() || loopbackRunning) return;
    setLoopbackRunning(true);
    setLoopbackResult(null);
    setLoopbackError('');
    try {
      const result = await invoke<MicrophoneTestResult>('test_system_loopback', { endpointId: data.deviceId });
      setLoopbackResult(result);
    } catch (error) {
      setLoopbackError(String(error));
    } finally {
      setLoopbackRunning(false);
    }
  };
  const choose = (item?: AudioDevice) => {
    onChange(node.id, { deviceId: item?.id, device: item?.name ?? `${data.label} · unassigned` });
    close();
  };
  const onPickerKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); close(); return; }
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
    const buttons = Array.from(pickerRef.current?.querySelectorAll<HTMLButtonElement>('[data-available-device]') ?? []);
    const current = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (document.activeElement === searchRef.current && event.key === 'ArrowDown' && buttons.length) {
      event.preventDefault(); buttons[0].focus();
    } else if (current >= 0) {
      event.preventDefault();
      if (event.key === 'ArrowUp' && current === 0) searchRef.current?.focus();
      else buttons[Math.max(0, Math.min(buttons.length - 1, current + (event.key === 'ArrowDown' ? 1 : -1)))]?.focus();
    }
  };
  const renderDevice = (item: AudioDevice) => <button
    key={item.id}
    type="button"
    className={`device-option${item.id === data.deviceId ? ' is-selected' : ''}${item.available ? '' : ' is-unavailable'}`}
    disabled={!item.available || captureRunning || outputRunning || loopbackRunning}
    data-available-device={item.available ? '' : undefined}
    title={`Endpoint ID: ${item.id}`}
    aria-label={`${item.name}, ${label.toLowerCase()}, ${deviceStateLabel(item.state)}${item.id === data.deviceId ? ', selected' : ''}, endpoint ID ${item.id}`}
    onClick={() => choose(item)}
  >
    <span className="device-option-main"><span className="device-option-name">{item.name}</span><span className="device-option-state">{item.id === data.deviceId ? 'Selected · ' : ''}{deviceStateLabel(item.state)}</span></span>
    {idHint(item) && <span className="device-option-id">{idHint(item)}</span>}
  </button>;

  return <div className="device-picker" ref={pickerRef}>
    <div className="device-picker-row">
      <button ref={triggerRef} type="button" className="device-trigger" aria-expanded={open} aria-controls={panelId} aria-label={`${label} device: ${selectedName}. ${selectedStatus}. Choose device`} onClick={() => { setOpen(!open); setQuery(''); setShowUnavailable(false); }}>
        <span className="device-trigger-copy"><span className="device-trigger-name" title={selectedName}>{selectedName}</span><span className="device-trigger-state">{label} · {selectedStatus}{selected && idHint(selected) ? ` · ${idHint(selected)}` : ''}</span></span><span className="device-trigger-chevron" aria-hidden="true">{open ? '▴' : '▾'}</span>
      </button>
      <button className="device-refresh" type="button" onClick={refreshDevices} disabled={deviceLoading || !isTauri() || captureRunning || outputRunning || loopbackRunning} title={isTauri() ? 'Refresh Windows audio endpoints' : 'Available in the desktop app'}>Refresh</button>
    </div>
    {open && <div className="device-picker-panel" id={panelId} onKeyDown={onPickerKeyDown}>
      <label className="device-search-label" htmlFor={`${panelId}-search`}>{label} devices · {available.length} available</label>
      <input id={`${panelId}-search`} ref={searchRef} className="device-search" type="search" value={query} onChange={(event) => setQuery(event.target.value)} placeholder="Search name or endpoint ID" />
      <div className="device-list">
        <button type="button" className="device-option device-clear" disabled={captureRunning || outputRunning || loopbackRunning} onClick={() => choose()}><span>Unassigned</span><span>{!data.deviceId ? 'Selected' : 'Clear assignment'}</span></button>
        {data.deviceId && !selected && <div className="device-missing"><strong>{data.device}</strong><span>Previously assigned · {deviceStatus ? 'Status unavailable' : 'Missing from Windows'}</span></div>}
        {matchingAvailable.map(renderDevice)}
        {!matchingAvailable.length && <p className="device-empty">{normalizedQuery ? 'No available devices match this search.' : deviceLoading ? 'Loading devices…' : 'No available devices found.'}</p>}
        {!!unavailable.length && (normalizedQuery ? (
          matchingUnavailable.length > 0 && <><div className="device-disclosure is-label">Unavailable matches ({matchingUnavailable.length})</div>{matchingUnavailable.map(renderDevice)}</>
        ) : <>
          <button type="button" className="device-disclosure" aria-expanded={showUnavailable} onClick={() => setShowUnavailable(!showUnavailable)}>{showUnavailable ? 'Hide' : 'Show'} unavailable ({unavailable.length})</button>
          {showUnavailable && unavailable.map(renderDevice)}
        </>)}
      </div>
    </div>}
    <p className="inspector-hint" role="status">{deviceStatus || `${available.length} available · ${unavailable.length} unavailable`}{deviceStatus.endsWith('.') ? '' : '.'} {data.kind === 'system' ? 'Loopback capture is not active.' : 'Selecting a device does not start audio capture or playback.'}</p>
    {data.kind === 'microphone' && <div className="device-test">
      <button type="button" className="device-test-button" onClick={runMicrophoneTest} disabled={!isTauri() || !data.deviceId || !selected?.available || deviceLoading || captureRunning || loopbackRunning}>
        {captureRunning ? 'Capturing for 3 seconds…' : 'Test microphone (3 sec)'}
      </button>
      <p className="inspector-hint">Starts only when pressed. Audio samples stay in Rust and are discarded; no audio is saved or sent to the UI.</p>
      {captureResult && <div className="device-test-result" role="status">
        <strong>{formatEndpointAudio(captureResult)}</strong>
        <span>{captureResult.frames.toLocaleString()} frames · {captureResult.packets} packets · {captureResult.elapsedMs} ms</span>
        <span>{captureResult.silentPackets} silent packets · {captureResult.discontinuities} discontinuities</span>
      </div>}
      {captureError && <p className="device-test-error" role="alert">Microphone test failed: {captureError}</p>}
    </div>}
    {data.kind === 'system' && <div className="device-test">
      <button type="button" className="device-test-button" onClick={runLoopbackTest} disabled={!isTauri() || !data.deviceId || !selected?.available || deviceLoading || loopbackRunning}>
        {loopbackRunning ? 'Capturing loopback…' : 'Test loopback (3 sec)'}
      </button>
      <p className="inspector-hint">Captures only this output endpoint while pressed. Audio stays in Rust and is discarded; play audio through this endpoint to see non-silent packets.</p>
      {loopbackResult && <div className="device-test-result" role="status">
        <strong>{formatEndpointAudio(loopbackResult)}</strong>
        <span>{loopbackResult.frames.toLocaleString()} frames · {loopbackResult.packets} packets · {loopbackResult.elapsedMs} ms</span>
        <span>{loopbackResult.silentPackets} silent packets · {loopbackResult.discontinuities} discontinuities</span>
      </div>}
      {loopbackError && <p className="device-test-error" role="alert">Loopback test failed: {loopbackError}</p>}
    </div>}
    {data.kind === 'output' && <div className="device-test">
      <button type="button" className="device-test-button" onClick={runOutputTest} disabled={!isTauri() || !data.deviceId || !selected?.available || deviceLoading || outputRunning || captureRunning || loopbackRunning}>
        {outputRunning ? 'Playing test tone…' : 'Test output (3 sec)'}
      </button>
      <p className="inspector-hint">Plays a low-level 440 Hz tone at −36 dBFS only when pressed. It does not change Windows audio settings.</p>
      {outputResult && <div className="device-test-result" role="status">
        <strong>{formatEndpointAudio(outputResult)}</strong>
        <span>{outputResult.toneHz} Hz tone · {outputResult.peakDbfs} dBFS</span>
        <span>{outputResult.framesSubmitted.toLocaleString()} frames submitted · {outputResult.elapsedMs} ms</span>
      </div>}
      {outputError && <p className="device-test-error" role="alert">Output test failed: {outputError}</p>}
    </div>}
  </div>;
}

export default function Inspector({ node, onChange, engineRunning }: Props) {
  const [activeBand, setActiveBand] = useState(1);
  const [devices, setDevices] = useState<AudioDevice[]>([]);
  const [deviceStatus, setDeviceStatus] = useState('Loading Windows audio devices…');
  const [deviceLoading, setDeviceLoading] = useState(true);
  const refreshDevices = useCallback(() => {
    if (!isTauri()) { setDeviceStatus('Device list is available in the desktop app.'); setDeviceLoading(false); return; }
    setDeviceLoading(true); setDeviceStatus('Loading Windows audio devices…');
    void invoke<AudioDevice[]>('list_audio_devices')
      .then((items) => { setDevices(items); setDeviceStatus(''); })
      .catch((error: unknown) => { setDevices([]); setDeviceStatus(`Could not enumerate devices: ${String(error)}`); })
      .finally(() => setDeviceLoading(false));
  }, []);
  useEffect(() => { refreshDevices(); }, [refreshDevices]);
  if (!node) return <aside className="inspector"><div className="inspector-hero"><div className="inspector-heading"><span>Inspector · Local state</span></div></div><div className="inspector-empty">Select a node to inspect its ports and settings.</div></aside>;
  const { data } = node;
  const isProcessor = ['gain', 'eq', 'mute', 'pan', 'limiter'].includes(data.kind);
  const bands = data.bands ?? defaultBands();
  const band = bands[activeBand];
  const deviceDirection = data.kind === 'microphone' ? 'input' : data.kind === 'system' || data.kind === 'output' ? 'output' : null;
  const setBand = (patch: Partial<Band>) => onChange(node.id, { bands: bands.map((item, index) => index === activeBand ? { ...item, ...patch } : item) });
  return <aside className="inspector" aria-label="Node inspector">
    <div className="inspector-hero"><div className="inspector-heading"><span className="inspector-kicker">Inspector · Local state</span><strong title={data.label}>{data.label}</strong><span className="inspector-subtitle">{data.subtitle}</span></div></div>
    {isProcessor && <div className="inspector-actions"><button className={`toggle ${data.bypass ? 'active' : ''}`} onClick={() => onChange(node.id, { bypass: !data.bypass })} aria-pressed={!!data.bypass} aria-label={`Bypass processing: ${data.bypass ? 'on' : 'off'}`} title="Bypass DSP processing while keeping the route connected">{data.bypass ? 'Ⅱ  Bypass on' : '▷  Bypass off'}</button><button className="text-button" onClick={() => onChange(node.id, { bypass: false, ...(data.kind === 'eq' ? { bands: defaultBands() } : {}), ...(data.kind === 'gain' ? { gain: 0 } : {}) })}>Reset</button></div>}
    {data.kind === 'eq' && <section className="inspector-section"><div className="section-label"><span>Filter response</span><span className="accent-pink">20 Hz — 20 kHz</span></div><EqPlot bands={bands} bypass={!!data.bypass} /><div className="band-tabs" role="group" aria-label="EQ band">{bandNames.map((name, index) => <button key={name} className={index === activeBand ? 'active' : ''} onClick={() => setActiveBand(index)} aria-pressed={index === activeBand}>{name}</button>)}</div><Slider label="Frequency" value={band.freq} display={`${band.freq} Hz`} min={40} max={16000} onChange={(freq) => setBand({ freq })} /><Slider label="Gain" value={band.gain} display={formatDb(band.gain)} min={-12} max={12} step={0.1} onChange={(gain) => setBand({ gain })} /><Slider label="Q factor" value={band.q} display={band.q.toFixed(2)} min={0.3} max={8} step={0.05} onChange={(q) => setBand({ q })} /></section>}
    {data.kind === 'gain' && <section className="inspector-section"><div className="section-label"><span>Output gain</span><span>−48 to +12 dB</span></div><Slider label="Level" value={data.gain ?? 0} display={formatDb(data.gain ?? 0)} min={-48} max={12} step={0.5} onChange={(gain) => onChange(node.id, { gain })} /></section>}
    {data.device && <section className="inspector-section"><div className="section-label"><span>Device assignment</span><span>{deviceDirection === 'input' ? 'Input' : 'Output'}</span></div>{deviceDirection ? <DevicePicker key={node.id} node={node} devices={devices} deviceStatus={deviceStatus} deviceLoading={deviceLoading} refreshDevices={refreshDevices} onChange={onChange} /> : <div className="device-field">{data.device}</div>}</section>}
    {!data.device && data.kind !== 'gain' && data.kind !== 'eq' && <section className="inspector-section"><div className="section-label">Configuration</div><div className="device-field">{data.kind === 'mapper' ? 'Mono → stereo' : data.kind === 'mixer' ? 'Two stereo inputs' : 'Editor preview'}</div><p className="inspector-hint">{engineRunning ? 'Live output peak and RMS levels appear on this node while signal is present.' : 'This node is available for graph editing. Start the engine to process its route.'}</p></section>}
    <div className="inspector-io"><span>In: {data.kind === 'mixer' ? '2 × stereo' : data.input ?? '—'}</span><span className="io-arrow">→</span><span>Out: {data.output ?? '—'}</span></div>
  </aside>;
}

import { Handle, Position, type NodeProps } from '@xyflow/react';
import type { GraphNode, Channels } from './graph';

export function Port({ id, type, channels, position, style, processing = false }: { id: string; type: 'source' | 'target'; channels: Channels; position: Position; style?: React.CSSProperties; processing?: boolean }) {
  return <Handle id={id} type={type} position={position} className={`audio-port ${channels}${processing ? ' processing' : ''}`} style={style} title={`${channels} audio ${type === 'source' ? 'output' : 'input'}`} aria-label={`${channels} audio ${type === 'source' ? 'output' : 'input'}${id === 'in-1' || id === 'in-2' ? ` ${id.slice(-1)}` : ''}`} />;
}

export default function AudioNode({ data, selected }: NodeProps<GraphNode>) {
  const { kind, input, output, number, label, subtitle } = data;
  const processing = ['gain', 'eq', 'mute', 'pan', 'limiter'].includes(kind);
  const category = ['microphone', 'system', 'test'].includes(kind) ? 'source' : processing ? 'processing' : ['mixer', 'mapper'].includes(kind) ? 'routing' : kind === 'meter' ? 'monitoring' : 'output';
  const detail = data.device ?? (kind === 'mapper' ? 'Mono → stereo' : kind === 'eq' ? (data.bypass ? 'Bypassed' : '3-band equalizer') : kind === 'gain' ? `${(data.gain ?? 0).toFixed(1)} dB` : kind === 'mixer' ? '2 stereo inputs' : 'Stereo audio');
  return <div className={`audio-node node-${category} node-${kind} ${selected ? 'is-selected' : ''}`}>
    {selected && <div className="selection-frame" aria-hidden="true"><i /><i /><i /><i /></div>}
    <div className="node-head"><span className="node-heading"><span className="node-kicker">{category}</span><span className="node-title">{label}</span><span className="node-subtitle">{subtitle}</span></span><span className="node-number" aria-label={`Node ${number}`}>{String(number).padStart(2, '0')}</span></div>
    <div className="node-content"><span className="node-detail" title={detail}>{detail}</span><span className="node-state"><i />{kind === 'eq' && data.bypass ? 'Bypass' : category === 'monitoring' ? 'Preview' : 'Ready'}</span></div>
    <div className="node-signal" aria-label="Demo signal meter, engine offline"><span /><span /><span /><span /><span /><span /><span /><span /><span /><span /><span /><span /><span /><span /><span /><span /><span /><span /><span /><span /><span /><span /><span /><span /></div>
    {input && (kind === 'mixer' ? <><Port id="in-1" type="target" channels={input} position={Position.Left} processing={processing} style={{ top: '43%' }} /><Port id="in-2" type="target" channels={input} position={Position.Left} processing={processing} style={{ top: '74%' }} /></> : <Port id="in" type="target" channels={input} position={Position.Left} processing={processing} />)}
    {output && <Port id="out" type="source" channels={output} position={Position.Right} processing={processing} />}
  </div>;
}

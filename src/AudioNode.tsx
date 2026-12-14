import { useContext } from 'react';
import { Handle, Position, type NodeProps } from '@xyflow/react';
import { NodeActivityContext } from './NodeActivityContext';
import type { GraphNode, Channels } from './graph';

export function Port({ id, type, channels, position, style, processing = false }: { id: string; type: 'source' | 'target'; channels: Channels; position: Position; style?: React.CSSProperties; processing?: boolean }) {
  return <Handle id={id} type={type} position={position} className={`audio-port ${channels}${processing ? ' processing' : ''}`} style={style} title={`${channels} audio ${type === 'source' ? 'output' : 'input'}`} aria-label={`${channels} audio ${type === 'source' ? 'output' : 'input'}${id === 'in-1' || id === 'in-2' ? ` ${id.slice(-1)}` : ''}`} />;
}

const nodeIcons: Record<GraphNode['data']['kind'], string> = {
  microphone: '◉', system: '▥', test: '∿', gain: '↗', mute: '◌', eq: '≋',
  pan: '↔', limiter: '▰', mixer: '⊞', mapper: '⇢', meter: '▥', output: '◧',
};

export default function AudioNode({ id, data, selected }: NodeProps<GraphNode>) {
  const { kind, input, output, number, label } = data;
  const activity = useContext(NodeActivityContext).get(id);
  const hasSignal = activity !== undefined && activity.peakDbfs > -90;
  const activityWidth = Math.max(0, Math.min(100, ((activity?.peakDbfs ?? -120) + 72) * (100 / 72)));
  const processing = ['gain', 'eq', 'mute', 'pan', 'limiter'].includes(kind);
  const category = ['microphone', 'system', 'test'].includes(kind) ? 'source' : processing ? 'processing' : ['mixer', 'mapper'].includes(kind) ? 'routing' : kind === 'meter' ? 'monitoring' : 'output';
  const categoryLabel = category === 'source' ? 'SOURCE' : category === 'processing' ? 'PROCESSING' : category === 'routing' ? 'ROUTING' : category === 'monitoring' ? 'MONITOR' : 'OUTPUT';
  const detail = data.device ?? (kind === 'mapper' ? 'Mono → Stereo' : kind === 'eq' ? '3-band equalizer' : kind === 'gain' ? `${(data.gain ?? 0).toFixed(1)} dB` : kind === 'mixer' ? '2 stereo inputs' : kind === 'mute' ? 'Signal gate' : 'Stereo audio');
  const bypassed = processing && !!data.bypass;

  return <div className={`audio-node node-${category} node-${kind} ${selected ? 'is-selected' : ''} ${bypassed ? 'is-bypassed' : ''} ${hasSignal ? 'has-signal' : ''}`} aria-label={`${label}${bypassed ? ', bypass on' : ''}${hasSignal ? ', signal active' : ''}`}>
    {selected && <div className="selection-frame" aria-hidden="true"><i /><i /><i /><i /></div>}
    <div className="node-head">
      <span className="node-icon" aria-hidden="true">{nodeIcons[kind]}</span>
      <span className="node-copy"><span className="node-kicker">{categoryLabel}</span><span className="node-title" title={label}>{label}</span></span>
      <span className="node-number" aria-label={`Node ${number}`}>{String(number).padStart(2, '0')}</span>
    </div>
    <div className="node-content"><span className="node-detail" title={detail}>{detail}</span>{bypassed && <span className="node-bypass" aria-label="Bypass enabled">BYPASS</span>}</div>
    {activity && <div className={`node-activity${activity.clipping ? ' is-clipping' : ''}`} role="img" aria-label={`${label} output peak ${activity.peakDbfs.toFixed(1)} dBFS, RMS ${activity.rmsDbfs.toFixed(1)} dBFS`} title={`Measured output · peak ${activity.peakDbfs.toFixed(1)} dBFS · RMS ${activity.rmsDbfs.toFixed(1)} dBFS`}><span className="node-activity-value">{activity.peakDbfs <= -120 ? 'NO SIGNAL' : `${activity.peakDbfs.toFixed(1)} dBFS`}</span><span className="node-activity-track"><i style={{ width: `${activityWidth}%` }} /></span></div>}
    <div className="node-io" aria-label={`Input ${input ?? 'none'}, output ${output ?? 'none'}`}>
      <span><i className="node-io-dot is-input" />{input ?? 'NO INPUT'}</span><span className="node-io-arrow" aria-hidden="true">→</span><span>{output ?? 'NO OUTPUT'}<i className="node-io-dot is-output" /></span>
    </div>
    {input && (kind === 'mixer' ? <><Port id="in-1" type="target" channels={input} position={Position.Left} processing={processing} style={{ top: '38%' }} /><Port id="in-2" type="target" channels={input} position={Position.Left} processing={processing} style={{ top: '65%' }} /></> : <Port id="in" type="target" channels={input} position={Position.Left} processing={processing} />)}
    {output && <Port id="out" type="source" channels={output} position={Position.Right} processing={processing} />}
  </div>;
}

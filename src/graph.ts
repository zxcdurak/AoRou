import type { Edge, Node } from '@xyflow/react';

export type Channels = 'mono' | 'stereo';
export type Kind = 'microphone' | 'system' | 'test' | 'gain' | 'mute' | 'eq' | 'pan' | 'limiter' | 'mixer' | 'mapper' | 'meter' | 'output';
export type Category = 'Sources' | 'Processing' | 'Routing' | 'Outputs';
export type Band = { freq: number; gain: number; q: number };
export type GraphData = {
  kind: Kind;
  number: number;
  label: string;
  subtitle: string;
  input: Channels | null;
  output: Channels | null;
  gain?: number;
  bypass?: boolean;
  bands?: Band[];
  device?: string;
  deviceId?: string;
};
export type GraphNode = Node<GraphData, 'audio'>;
export type GraphEdge = Edge;
export type Graph = { nodes: GraphNode[]; edges: GraphEdge[] };

type Descriptor = { kind: Kind; label: string; category: Category; input: Channels | null; output: Channels | null; subtitle: string };
export const descriptors: Descriptor[] = [
  { kind: 'microphone', label: 'Microphone', category: 'Sources', input: null, output: 'mono', subtitle: 'Source · Mono' },
  { kind: 'system', label: 'System Audio', category: 'Sources', input: null, output: 'stereo', subtitle: 'Loopback · Stereo' },
  { kind: 'test', label: 'Test Signal', category: 'Sources', input: null, output: 'stereo', subtitle: 'Source · Stereo' },
  { kind: 'gain', label: 'Gain', category: 'Processing', input: 'stereo', output: 'stereo', subtitle: 'Processing · Stereo' },
  { kind: 'mute', label: 'Mute', category: 'Processing', input: 'stereo', output: 'stereo', subtitle: 'Processing · Stereo' },
  { kind: 'eq', label: 'Parametric EQ', category: 'Processing', input: 'stereo', output: 'stereo', subtitle: 'Processing · 3-band' },
  { kind: 'pan', label: 'Pan / Balance', category: 'Processing', input: 'stereo', output: 'stereo', subtitle: 'Processing · Stereo' },
  { kind: 'limiter', label: 'Safety Limiter', category: 'Processing', input: 'stereo', output: 'stereo', subtitle: 'Processing · Stereo' },
  { kind: 'mixer', label: 'Mixer', category: 'Routing', input: 'stereo', output: 'stereo', subtitle: 'Routing · 2 in' },
  { kind: 'mapper', label: 'Channel Mapper', category: 'Routing', input: 'mono', output: 'stereo', subtitle: 'Routing · Mono → Stereo' },
  { kind: 'meter', label: 'Meter', category: 'Outputs', input: 'stereo', output: 'stereo', subtitle: 'Monitoring · Stereo' },
  { kind: 'output', label: 'Audio Output', category: 'Outputs', input: 'stereo', output: null, subtitle: 'Output · Stereo' },
];

export const defaultBands = (): Band[] => [
  { freq: 140, gain: -2, q: 0.9 },
  { freq: 1240, gain: 3.2, q: 1.4 },
  { freq: 6800, gain: 1.8, q: 1.1 },
];

export function makeNode(kind: Kind, number: number, position: { x: number; y: number }): GraphNode {
  const descriptor = descriptors.find((item) => item.kind === kind)!;
  return {
    id: `node-${number}`, type: 'audio', position,
    data: {
      kind, number, label: descriptor.label, subtitle: descriptor.subtitle,
      input: descriptor.input, output: descriptor.output,
      ...(kind === 'gain' ? { gain: -3.5 } : {}),
      ...(kind === 'eq' ? { bands: defaultBands() } : {}),
      ...(kind === 'microphone' ? { device: 'Microphone · unassigned' } : {}),
      ...(kind === 'system' ? { device: 'System audio · unassigned' } : {}),
      ...(kind === 'output' ? { device: 'Output device · unassigned' } : {}),
    },
  };
}

const initialKinds: Kind[] = ['microphone', 'mapper', 'gain', 'eq', 'output'];
export function exampleGraph(): Graph {
  const positions = [
    { x: 40, y: 80 }, { x: 320, y: 80 }, { x: 600, y: 80 },
    { x: 320, y: 320 }, { x: 600, y: 320 },
  ];
  const nodes = initialKinds.map((kind, index) => makeNode(kind, index + 1, positions[index]));
  nodes[3].selected = true;
  const edges = nodes.slice(0, -1).map((node, index) => ({
    id: `edge-${index + 1}`, source: node.id, target: nodes[index + 1].id,
    sourceHandle: 'out', targetHandle: 'in', type: 'smoothstep',
    className: node.data.kind === 'gain' || node.data.kind === 'eq' ? 'processing-wire' : 'source-wire',
  }));
  return { nodes, edges };
}

export function inputChannels(node: GraphNode, handle: string | null): Channels | null {
  return node.data.kind === 'mixer' && (handle === 'in-1' || handle === 'in-2') ? 'stereo' : handle === 'in' ? node.data.input : null;
}

export function connectionError(graph: Graph, sourceId: string | null, targetId: string | null, sourceHandle: string | null, targetHandle: string | null): string | null {
  const source = graph.nodes.find((node) => node.id === sourceId);
  const target = graph.nodes.find((node) => node.id === targetId);
  if (!source || !target || sourceHandle !== 'out' || !source.data.output) return 'Connect from an output port';
  const input = inputChannels(target, targetHandle);
  if (!input) return 'Connect to an input port';
  if (source.data.output !== input) return `${source.data.output} output cannot connect to ${input} input. Add a Channel Mapper`;
  if (graph.edges.some((edge) => edge.target === targetId && edge.targetHandle === targetHandle)) return 'This input already has a connection';
  if (sourceId === targetId) return 'A node cannot feed itself';
  const next = new Map<string, string[]>();
  for (const edge of graph.edges) next.set(edge.source, [...(next.get(edge.source) ?? []), edge.target]);
  const seen = new Set<string>();
  const pending = [targetId!];
  while (pending.length) {
    const id = pending.pop()!;
    if (id === sourceId) return 'Feedback cycles are not supported';
    if (seen.has(id)) continue;
    seen.add(id);
    pending.push(...(next.get(id) ?? []));
  }
  return null;
}

// Peaking EQ magnitude from standard biquad coefficients, evaluated at 48 kHz.
export function eqResponse(bands: Band[], frequency: number): number {
  const sampleRate = 48000;
  return bands.reduce((total, band) => {
    const amplitude = Math.pow(10, band.gain / 40);
    const omega = 2 * Math.PI * band.freq / sampleRate;
    const alpha = Math.sin(omega) / (2 * band.q);
    const a0 = 1 + alpha / amplitude;
    const b0 = 1 + alpha * amplitude;
    const b1 = -2 * Math.cos(omega);
    const b2 = 1 - alpha * amplitude;
    const a1 = b1;
    const a2 = 1 - alpha / amplitude;
    const w = 2 * Math.PI * frequency / sampleRate;
    const cos = Math.cos(w);
    const sin = Math.sin(w);
    const numerator = Math.hypot(b0 + b1 * cos + b2 * Math.cos(2 * w), -b1 * sin - b2 * Math.sin(2 * w));
    const denominator = Math.hypot(a0 + a1 * cos + a2 * Math.cos(2 * w), -a1 * sin - a2 * Math.sin(2 * w));
    return total + 20 * Math.log10(numerator / denominator);
  }, 0);
}

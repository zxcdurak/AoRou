import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { ReactFlow, ReactFlowProvider, addEdge, useReactFlow, type Connection, type NodeChangeset, type EdgeChangeset } from '@xyflow/react';
import '@xyflow/react/dist/style.css';
import AudioNode from './AudioNode';
import Inspector from './Inspector';
import FluidDots, { type FluidDotsHandle } from './FluidDots';
import { NodeActivityContext, type NodeActivity } from './NodeActivityContext';
import { connectionError, defaultBands, descriptors, exampleGraph, makeNode, type Graph, type GraphData, type GraphNode, type Kind } from './graph';
import './App.css';

const nodeTypes = { audio: AudioNode };
const categories = ['Sources', 'Processing', 'Routing', 'Outputs'] as const;
const initial = exampleGraph();
const copyGraph = (graph: Graph): Graph => ({ nodes: graph.nodes.map((node) => ({ ...node, position: { ...node.position }, data: { ...node.data, bands: node.data.bands?.map((band) => ({ ...band })) } })), edges: graph.edges.map((edge) => ({ ...edge })) });
type EngineLifecycle = 'stopped' | 'starting' | 'running' | 'stopping' | 'failed';
type EngineStatus = { state: EngineLifecycle; graphRevision: number | null; counters: { capturePackets: number; silentCapturePackets: number; captureDiscontinuities: number; captureUnderrunFrames: number; captureRingOverrunFrames: number; renderedFrames: number } | null; nodeActivity: (NodeActivity & { nodeId: string })[]; canStop: boolean; error: string | null };
type ProjectDevice = { endpointId: string; displayName: string };
type ProjectNodeKind = { type: Kind; channels?: 'mono' | 'stereo'; device?: ProjectDevice; gainDb?: number; bypass?: boolean; muted?: boolean; bands?: { frequencyHz: number; gainDb: number; q: number }[]; balance?: number; ceilingDbfs?: number; releaseMs?: number; inputCount?: number };
const channelsFor = (node: GraphNode): 'mono' | 'stereo' => node.data.input ?? node.data.output ?? 'stereo';
const projectNodeKind = (node: GraphNode): ProjectNodeKind => {
  const { kind, deviceId, device, gain = 0, bypass = false, bands } = node.data;
  const deviceRef = deviceId ? { endpointId: deviceId, displayName: device ?? node.data.label } : undefined;
  switch (kind) {
    case 'microphone': case 'system': case 'output':
      return { type: kind, channels: channelsFor(node), ...(deviceRef ? { device: deviceRef } : {}) };
    case 'test': case 'meter':
      return { type: kind, channels: channelsFor(node) };
    case 'gain':
      return { type: kind, channels: channelsFor(node), gainDb: gain, bypass };
    case 'mute':
      return { type: kind, channels: channelsFor(node), muted: false, bypass };
    case 'eq':
      return { type: kind, channels: channelsFor(node), bands: (bands ?? defaultBands()).map((band) => ({ frequencyHz: band.freq, gainDb: band.gain, q: band.q })), bypass };
    case 'pan':
      return { type: kind, channels: channelsFor(node), balance: 0, bypass };
    case 'limiter':
      return { type: kind, channels: channelsFor(node), ceilingDbfs: -1, releaseMs: 100, bypass };
    case 'mixer':
      return { type: kind, channels: channelsFor(node), inputCount: 2 };
    case 'mapper':
      return { type: kind };
  }
};
const makeProjectDocument = (graph: Graph) => ({
  format: 'aurou-project', schemaVersion: 1, projectId: 'aurou-local-project',
  graph: {
    nodes: graph.nodes.map((node) => ({ id: node.id, position: { x: node.position.x, y: node.position.y }, kind: projectNodeKind(node) })),
    edges: graph.edges.map((edge) => ({ id: edge.id, source: edge.source, sourcePort: edge.sourceHandle ?? 'out', target: edge.target, targetPort: edge.targetHandle ?? 'in' })),
  },
});
const initialEngineStatus: EngineStatus = { state: 'stopped', graphRevision: null, counters: null, nodeActivity: [], canStop: false, error: null };

function Workspace() {
  const [graph, setGraph] = useState<Graph>(initial);
  const graphRef = useRef(graph);
  const past = useRef<Graph[]>([]);
  const future = useRef<Graph[]>([]);
  const nextId = useRef(6);
  const [revision, setRevision] = useState(0);
  const [selectedId, setSelectedId] = useState<string | null>('node-4');
  const [query, setQuery] = useState('');
  const [notice, setNotice] = useState('Example graph · Local UI state');
  const [engineStatus, setEngineStatus] = useState<EngineStatus>(initialEngineStatus);
  useEffect(() => {
    if (!isTauri()) return;
    let cancelled = false;
    let timer = 0;
    const poll = async () => {
      try { const status = await invoke<EngineStatus>('audio_engine_status'); if (!cancelled) setEngineStatus(status); }
      catch (error) { if (!cancelled) setEngineStatus((current) => ({ ...current, error: String(error) })); }
      if (!cancelled && engineStatus.state !== 'stopped' && engineStatus.state !== 'failed') timer = window.setTimeout(poll, 80);
    };
    void poll();
    return () => { cancelled = true; window.clearTimeout(timer); };
  }, [engineStatus.state]);
  const startEngine = useCallback(async () => {
    if (!isTauri()) { setNotice('Audio engine controls are available in the desktop app.'); return; }
    setEngineStatus({ ...initialEngineStatus, state: 'starting', graphRevision: revision });
    setNotice('Preparing audio graph…');
    try {
      const status = await invoke<EngineStatus>('start_audio_engine', { request: { graphRevision: revision, project: makeProjectDocument(graphRef.current) } });
      setEngineStatus(status);
      setNotice(status.state === 'running' ? `Audio engine running · revision ${status.graphRevision}` : status.error ?? `Audio engine ${status.state}`);
    } catch (error) {
      setEngineStatus({ ...initialEngineStatus, state: 'failed', graphRevision: revision, error: String(error) });
      setNotice(`Audio engine failed: ${String(error)}`);
    }
  }, [revision]);
  const stopEngine = useCallback(async () => {
    setEngineStatus((current) => ({ ...current, state: 'stopping' }));
    try {
      const status = await invoke<EngineStatus>('stop_audio_engine');
      setEngineStatus(status);
      setNotice(status.error ?? 'Audio engine stopped');
    } catch (error) {
      setEngineStatus((current) => ({ ...current, state: 'failed', error: String(error) }));
      setNotice(`Audio engine stop failed: ${String(error)}`);
    }
  }, []);
  const [libraryOpen, setLibraryOpen] = useState(true);
  const [settingsOpen, setSettingsOpen] = useState(true);
  const [libraryWidth, setLibraryWidth] = useState(220);
  const settingsCloseRef = useRef<HTMLButtonElement>(null);
  const [zoom, setZoom] = useState(1);
  const [previewMotion, setPreviewMotion] = useState(true);
  const [menu, setMenu] = useState<{ x: number; y: number; flow: { x: number; y: number }; nodeId: string | null; edgeId: string | null } | null>(null);
  const canvasRef = useRef<HTMLElement>(null);
  const fluidDotsRef = useRef<FluidDotsHandle>(null);
  const { screenToFlowPosition, zoomIn, zoomOut, setViewport } = useReactFlow();
  const centerGraph = useCallback(() => {
    const area = canvasRef.current;
    if (!area || !graphRef.current.nodes.length) return;
    const bounds = area.getBoundingClientRect();
    const nodes = graphRef.current.nodes;
    const left = Math.min(...nodes.map((node) => node.position.x));
    const top = Math.min(...nodes.map((node) => node.position.y));
    const right = Math.max(...nodes.map((node) => node.position.x + 204));
    const bottom = Math.max(...nodes.map((node) => node.position.y + 118));
    const scale = Math.min(1, (bounds.width - 112) / (right - left), (bounds.height - 112) / (bottom - top));
    const zoom = Math.max(0.35, scale);
    void setViewport({ x: (bounds.width - (right - left) * zoom) / 2 - left * zoom, y: (bounds.height - (bottom - top) * zoom) / 2 - top * zoom, zoom }, { duration: 180 });
  }, [setViewport]);
  const setCurrent = useCallback((next: Graph) => { graphRef.current = next; setGraph(next); setRevision((value) => value + 1); }, []);
  const commit = useCallback((next: Graph) => { past.current.push(copyGraph(graphRef.current)); if (past.current.length > 50) past.current.shift(); future.current = []; setCurrent(next); }, [setCurrent]);
  const undo = useCallback(() => { const previous = past.current.pop(); if (!previous) return; future.current.push(copyGraph(graphRef.current)); setCurrent(previous); setSelectedId(previous.nodes.find((node) => node.selected)?.id ?? null); setNotice('Edit undone'); }, [setCurrent]);
  const redo = useCallback(() => { const next = future.current.pop(); if (!next) return; past.current.push(copyGraph(graphRef.current)); setCurrent(next); setSelectedId(next.nodes.find((node) => node.selected)?.id ?? null); setNotice('Edit restored'); }, [setCurrent]);
  const addNode = useCallback((kind: Kind, position?: { x: number; y: number }) => {
    const number = nextId.current++;
    const fallback = screenToFlowPosition({ x: window.innerWidth * 0.53, y: window.innerHeight * 0.48 });
    const node = makeNode(kind, number, position ?? { x: fallback.x + (number % 3) * 28, y: fallback.y + (number % 3) * 32 });
    node.selected = true;
    commit({ ...graphRef.current, nodes: [...graphRef.current.nodes.map((item) => ({ ...item, selected: false })), node] });
    setSelectedId(node.id); setSettingsOpen(true); setNotice(`${node.data.label} added to graph`); setMenu(null);
  }, [commit, screenToFlowPosition]);
  const selectAll = useCallback(() => {
    const next = { nodes: graphRef.current.nodes.map((node) => ({ ...node, selected: true })), edges: graphRef.current.edges.map((edge) => ({ ...edge, selected: true })) };
    graphRef.current = next; setGraph(next); setSelectedId(next.nodes[0]?.id ?? null); setMenu(null);
  }, []);
  const clearSelection = useCallback(() => {
    const next = { nodes: graphRef.current.nodes.map((node) => ({ ...node, selected: false })), edges: graphRef.current.edges.map((edge) => ({ ...edge, selected: false })) };
    graphRef.current = next; setGraph(next); setSelectedId(null); setSettingsOpen(false); setMenu(null);
  }, []);
  const deleteSelected = useCallback(() => {
    const current = graphRef.current;
    const selectedIds = new Set(current.nodes.filter((node) => node.selected || node.id === selectedId).map((node) => node.id));
    const removedEdges = current.edges.filter((edge) => selectedIds.has(edge.source) || selectedIds.has(edge.target) || edge.selected);
    const removedNodes = current.nodes.filter((node) => selectedIds.has(node.id));
    if (!removedNodes.length && !removedEdges.length) { setMenu(null); return; }
    removedNodes.forEach((node) => document.querySelector<HTMLElement>(`.react-flow__node[data-id="${node.id}"]`)?.classList.add('is-exiting'));
    removedEdges.forEach((edge) => document.querySelector<HTMLElement>(`.react-flow__edge[data-id="${edge.id}"]`)?.classList.add('is-exiting'));
    window.setTimeout(() => {
      const latest = graphRef.current;
      commit({ nodes: latest.nodes.filter((node) => !selectedIds.has(node.id)), edges: latest.edges.filter((edge) => !removedEdges.some((removed) => removed.id === edge.id)) });
    }, 260);
    setSelectedId(null); setSettingsOpen(false); setMenu(null); setNotice(`${removedNodes.length} node${removedNodes.length === 1 ? '' : 's'} and ${removedEdges.length} connection${removedEdges.length === 1 ? '' : 's'} removed`);
  }, [commit, selectedId]);
  const duplicateSelected = useCallback(() => {
    const current = graphRef.current;
    const selected = current.nodes.filter((node) => node.selected || node.id === selectedId);
    if (!selected.length) { setMenu(null); return; }
    const ids = new Map<string, string>();
    const copies = selected.map((node) => {
      const id = `node-${nextId.current++}`;
      ids.set(node.id, id);
      return { ...node, id, selected: true, position: { x: node.position.x + 36, y: node.position.y + 36 }, data: { ...node.data, number: Number(id.slice(5)), bands: node.data.bands?.map((band) => ({ ...band })) } };
    });
    const copiedEdges = current.edges.filter((edge) => ids.has(edge.source) && ids.has(edge.target)).map((edge) => ({ ...edge, id: `edge-${ids.get(edge.source)}-${ids.get(edge.target)}`, source: ids.get(edge.source)!, target: ids.get(edge.target)!, selected: false }));
    commit({ nodes: [...current.nodes.map((node) => ({ ...node, selected: false })), ...copies], edges: [...current.edges.map((edge) => ({ ...edge, selected: false })), ...copiedEdges] });
    setSelectedId(copies[0].id); setMenu(null); setNotice(`${copies.length} node${copies.length === 1 ? '' : 's'} duplicated`);
  }, [commit, selectedId]);
  const deleteEdge = useCallback((edgeId: string) => {
    document.querySelector<HTMLElement>(`.react-flow__edge[data-id="${edgeId}"]`)?.classList.add('is-exiting');
    window.setTimeout(() => {
      const latest = graphRef.current;
      commit({ ...latest, edges: latest.edges.filter((edge) => edge.id !== edgeId) });
    }, 260);
    setMenu(null); setNotice('Connection removed');
  }, [commit]);
  const openContextMenu = (event: MouseEvent | React.MouseEvent<Element, MouseEvent>, nodeId: string | null, edgeId: string | null = null) => {
    event.preventDefault();
    const bounds = canvasRef.current?.getBoundingClientRect();
    if (!bounds) return;
    if (nodeId) {
      const clicked = graphRef.current.nodes.find((node) => node.id === nodeId);
      if (clicked && !clicked.selected) {
        const next = { ...graphRef.current, nodes: graphRef.current.nodes.map((node) => ({ ...node, selected: node.id === nodeId })), edges: graphRef.current.edges.map((edge) => ({ ...edge, selected: false })) };
        graphRef.current = next; setGraph(next);
      }
      setSelectedId(nodeId);
    } else if (edgeId) {
      const next = { ...graphRef.current, nodes: graphRef.current.nodes.map((node) => ({ ...node, selected: false })), edges: graphRef.current.edges.map((edge) => ({ ...edge, selected: edge.id === edgeId })) };
      graphRef.current = next; setGraph(next); setSelectedId(null);
    }
    setMenu({ x: Math.max(8, Math.min(event.clientX - bounds.left, bounds.width - 228)), y: Math.max(8, Math.min(event.clientY - bounds.top, bounds.height - 400)), flow: screenToFlowPosition({ x: event.clientX, y: event.clientY }), nodeId, edgeId });
  };
  const changeData = useCallback((id: string, patch: Partial<GraphData>) => {
    commit({ ...graphRef.current, nodes: graphRef.current.nodes.map((node) => node.id === id ? { ...node, data: { ...node.data, ...patch } } : node) });
    setNotice('Configuration changed · Editor only');
  }, [commit]);
  const closeSettings = useCallback(() => {
    setSettingsOpen(false);
    window.requestAnimationFrame(() => {
      if (!selectedId) return;
      document.querySelector<HTMLElement>(`.react-flow__node[data-id="${selectedId}"]`)?.focus();
    });
  }, [selectedId]);
  const onNodesChange = useCallback((changes: NodeChangeset<GraphNode>) => {
    if (changes.getByType('remove').length > 0) return;
    const nextNodes = changes.applyTo(graphRef.current.nodes);
    graphRef.current = { ...graphRef.current, nodes: nextNodes }; setGraph(graphRef.current);
  }, []);
  const onEdgesChange = useCallback((changes: EdgeChangeset) => {
    if (changes.getByType('remove').length > 0) return;
    const next = { ...graphRef.current, edges: changes.applyTo(graphRef.current.edges) };
    graphRef.current = next; setGraph(next);
  }, []);
  const onConnect = useCallback((connection: Connection) => {
    const error = connectionError(graphRef.current, connection.source, connection.target, connection.sourceHandle, connection.targetHandle);
    if (error) { setNotice(error); return; }
    const sourceKind = graphRef.current.nodes.find((node) => node.id === connection.source)?.data.kind;
    const className = sourceKind && ['gain', 'eq', 'mute', 'pan', 'limiter'].includes(sourceKind) ? 'processing-wire' : 'source-wire';
    const edges = addEdge({ ...connection, type: 'smoothstep', className }, graphRef.current.edges);
    commit({ ...graphRef.current, edges });
    setNotice('Connection added · Editor only');
  }, [commit]);
  const isValidConnection = useCallback((connection: Connection | Graph['edges'][number]) => !connectionError(graphRef.current, connection.source, connection.target, connection.sourceHandle ?? null, connection.targetHandle ?? null), []);
  const onDrop = useCallback((event: React.DragEvent) => { event.preventDefault(); const kind = event.dataTransfer.getData('application/aurou-node') as Kind; if (!descriptors.some((item) => item.kind === kind)) return; addNode(kind, screenToFlowPosition({ x: event.clientX, y: event.clientY })); }, [addNode, screenToFlowPosition]);
  const onKeyDown = useCallback((event: KeyboardEvent) => {
    if (event.key === 'Escape' && settingsOpen) { event.preventDefault(); closeSettings(); return; }
    if (settingsOpen) return;
    if (event.target instanceof Element && event.target.closest('input,textarea,select,[contenteditable="true"]')) return;
    const modifier = event.ctrlKey || event.metaKey;
    if (modifier && event.key.toLowerCase() === 'z') { event.preventDefault(); if (event.shiftKey) redo(); else undo(); }
    else if (modifier && event.key.toLowerCase() === 'y') { event.preventDefault(); redo(); }
    else if (modifier && (event.key.toLowerCase() === 'a' || event.code === 'KeyA')) { event.preventDefault(); selectAll(); }
    else if (modifier && event.key.toLowerCase() === 'd') { event.preventDefault(); duplicateSelected(); }
    else if (event.key === 'Delete' || event.key === 'Backspace') { event.preventDefault(); deleteSelected(); }
    else if (event.key === 'Escape') { event.preventDefault(); clearSelection(); }
  }, [undo, redo, selectAll, duplicateSelected, deleteSelected, clearSelection, settingsOpen, closeSettings]);
  useEffect(() => { window.addEventListener('keydown', onKeyDown); return () => window.removeEventListener('keydown', onKeyDown); }, [onKeyDown]);
  useEffect(() => {
    const area = canvasRef.current;
    if (!area) return;
    const observer = new ResizeObserver(() => centerGraph());
    observer.observe(area);
    return () => observer.disconnect();
  }, [centerGraph]);
  const resizeLibrary = (event: React.PointerEvent) => {
    event.preventDefault();
    const startX = event.clientX;
    const original = libraryWidth;
    const onMove = (move: PointerEvent) => setLibraryWidth(Math.max(220, Math.min(480, original + move.clientX - startX)));
    const onUp = () => { window.removeEventListener('pointermove', onMove); window.removeEventListener('pointerup', onUp); };
    window.addEventListener('pointermove', onMove); window.addEventListener('pointerup', onUp);
  };
  const selectedNode = graph.nodes.find((node) => node.id === selectedId);
  const activeGraphRevision = engineStatus.state === 'running' ? engineStatus.graphRevision : null;
  const engineLabel = engineStatus.state === 'running' ? `Running · revision ${activeGraphRevision}` : engineStatus.state[0].toUpperCase() + engineStatus.state.slice(1);
  const engineBusy = engineStatus.state === 'starting' || engineStatus.state === 'stopping';
  const activityByNode = useMemo(() => {
    const activity = new Map<string, NodeActivity>();
    if (engineStatus.state === 'running') {
      for (const item of engineStatus.nodeActivity) {
        activity.set(item.nodeId, { peakDbfs: item.peakDbfs, rmsDbfs: item.rmsDbfs, clipping: item.clipping });
      }
    }
    return activity;
  }, [engineStatus.state, engineStatus.nodeActivity]);
  useEffect(() => { if (settingsOpen) settingsCloseRef.current?.focus(); }, [settingsOpen]);
  return <div className="app-shell" style={{ '--library-width': libraryOpen ? `${libraryWidth}px` : '0px' } as React.CSSProperties}>
    <header className="topbar" inert={settingsOpen}>
      <div className="toolbar-group brand-group"><div className="brand-title">AuRou</div><span className="toolbar-divider" /><span className="project-name">Untitled Route <span className="subtle">· Editor preview</span></span></div>
      <div className="toolbar-group transport-group"><button className="icon-button" title="Undo (Ctrl+Z)" aria-label="Undo" disabled={!past.current.length} onClick={undo}>↶</button><button className="icon-button" title="Redo (Ctrl+Shift+Z)" aria-label="Redo" disabled={!future.current.length} onClick={redo}>↷</button><span className="toolbar-divider" /><span className={`engine-pill engine-${engineStatus.state}`}><span className="engine-dot" />{engineLabel}</span>{engineStatus.canStop ? <button className="text-button engine-action" onClick={stopEngine} disabled={engineStatus.state === 'stopping'}>Stop</button> : <button className="text-button engine-action" onClick={startEngine} disabled={!isTauri() || engineBusy || engineStatus.state === 'running'} title={isTauri() ? 'Start the selected audio route' : 'Available in the desktop app'}>Start audio</button>}</div>
      <div className="toolbar-group right-group"><button className="text-button panel-toggle" onClick={() => setLibraryOpen(!libraryOpen)} aria-label={libraryOpen ? 'Hide node library' : 'Show node library'}>{libraryOpen ? 'Hide library' : 'Show library'}</button><button className="text-button panel-toggle" onClick={() => setSettingsOpen(true)} disabled={!selectedNode} aria-label="Open selected node settings">Node settings</button></div>
    </header>
    {libraryOpen && <aside className="library" aria-label="Node library" inert={settingsOpen}><div className="panel-header"><h2 className="panel-title">Node library</h2><span className="panel-count">{descriptors.length} nodes</span></div><div className="search-wrap"><svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="11" cy="11" r="7" /><path d="m16 16 5 5" /></svg><input value={query} onChange={(event) => setQuery(event.target.value)} placeholder="Search nodes" aria-label="Search nodes" /></div><div className="library-list">{categories.map((category) => { const items = descriptors.filter((item) => item.category === category && item.label.toLowerCase().includes(query.toLowerCase().trim())); return items.length > 0 && <section className="library-category" key={category}><div className="category-heading"><span>{category}</span><span>{String(items.length).padStart(2, '0')}</span></div>{items.map((item) => <button className="library-item" key={item.kind} onClick={() => addNode(item.kind)} draggable onDragStart={(event) => { event.dataTransfer.setData('application/aurou-node', item.kind); event.dataTransfer.effectAllowed = 'copy'; }} title={`Add ${item.label} to graph`}><span className={`category-square ${category.toLowerCase()}`} /><span>{item.label}</span><span className="library-plus">+</span></button>)}</section>; })}{!descriptors.some((item) => item.label.toLowerCase().includes(query.toLowerCase().trim())) && <p className="empty-search">No matching nodes</p>}</div><div className="library-foot">Click or drag a node onto the canvas</div></aside>}
    {libraryOpen && <div className="resize-handle resize-left" role="separator" aria-label="Resize node library" onPointerDown={resizeLibrary} />}
    <main ref={canvasRef} inert={settingsOpen} className={`canvas-area ${previewMotion ? 'motion-on' : 'motion-off'}`} aria-label="Audio routing graph" onPointerMove={(event) => { const bounds = event.currentTarget.getBoundingClientRect(); fluidDotsRef.current?.move(event.clientX - bounds.left, event.clientY - bounds.top); }} onPointerLeave={() => fluidDotsRef.current?.leave()} onDrop={onDrop} onDragOver={(event) => { event.preventDefault(); event.dataTransfer.dropEffect = 'copy'; }}>
      <FluidDots ref={fluidDotsRef} />
      <NodeActivityContext.Provider value={activityByNode}><ReactFlow nodes={graph.nodes} edges={graph.edges} nodeTypes={nodeTypes} onNodesChange={onNodesChange} onEdgesChange={onEdgesChange} onConnect={onConnect} isValidConnection={isValidConnection} onConnectEnd={(_, state) => { if (!state.isValid && state.fromNode) { const error = state.toNode ? connectionError(graphRef.current, state.fromNode.id, state.toNode.id, state.fromHandle.id ?? null, state.toHandle?.id ?? null) : null; setNotice(error ?? 'Drop onto a compatible input. Mono microphone output needs a Channel Mapper before stereo nodes.'); } }} onNodeDragStart={() => { past.current.push(copyGraph(graphRef.current)); future.current = []; }} onNodeDragStop={() => setRevision((value) => value + 1)} onNodeClick={(_, node) => { setSelectedId(node.id); setSettingsOpen(true); }} onPaneClick={() => { setSelectedId(null); setSettingsOpen(false); setMenu(null); }} onSelectionChange={({ nodes }) => { setSelectedId(nodes[0]?.id ?? null); if (!nodes.length) setSettingsOpen(false); }} onPaneContextMenu={(event) => openContextMenu(event, null)} onNodeContextMenu={(event, node) => openContextMenu(event, node.id)} onEdgeContextMenu={(event, edge) => openContextMenu(event, null, edge.id)} onMoveEnd={(_, viewport) => setZoom(viewport.zoom)} onInit={() => requestAnimationFrame(centerGraph)} minZoom={0.35} maxZoom={1.7} panOnDrag={[1]} selectionOnDrag deleteKeyCode={null} multiSelectionKeyCode={['Shift', 'Control']} defaultEdgeOptions={{ type: 'smoothstep' }} /></NodeActivityContext.Provider>
      <div className="canvas-caption">Route canvas <span>/</span> 01</div><div className={`canvas-status-chip${activeGraphRevision !== null ? ' is-live' : ''}`}><i aria-hidden="true" />{activeGraphRevision === null ? 'Editor only' : `Live · revision ${activeGraphRevision}`}</div>
      <div className="canvas-controls"><button onClick={() => zoomOut()} aria-label="Zoom out">−</button><span>{Math.round(zoom * 100)}%</span><button onClick={() => zoomIn()} aria-label="Zoom in">+</button><span className="toolbar-divider" /><button onClick={centerGraph}>Fit view</button><span className="toolbar-divider" /><button className={`motion-toggle ${previewMotion ? 'active' : ''}`} onClick={() => setPreviewMotion((value) => !value)} aria-pressed={previewMotion} title="Decorative canvas motion; measured signal levels appear on nodes while the engine is running">{previewMotion ? 'Motion on' : 'Motion off'}</button></div>
      <div className="canvas-legend"><span><i className="legend-mono" />Mono</span><span><i className="legend-stereo" />Stereo</span></div>
      {menu && <div className="context-menu" style={{ left: menu.x, top: menu.y }} role="menu" aria-label="Graph context menu" onContextMenu={(event) => event.preventDefault()}><div className="context-heading">Canvas</div><button role="menuitem" onClick={selectAll}>Select all nodes <span>Ctrl+A</span></button><button role="menuitem" onClick={() => { centerGraph(); setMenu(null); }}>Fit view</button>{menu.edgeId ? <><div className="context-heading">Connection</div><button role="menuitem" onClick={() => deleteEdge(menu.edgeId!)}>Remove connection <span>Del</span></button></> : (menu.nodeId || graph.nodes.some((node) => node.selected)) && <><div className="context-heading">Selection</div><button role="menuitem" onClick={duplicateSelected}>Duplicate selected nodes <span>Ctrl+D</span></button><button role="menuitem" onClick={deleteSelected}>Delete selected nodes <span>Del</span></button></>}<div className="context-heading">Add node</div>{categories.map((category) => <section className="context-category" key={category}><div>{category}</div>{descriptors.filter((item) => item.category === category).map((item) => <button role="menuitem" key={item.kind} onClick={() => addNode(item.kind, menu.flow)}>{item.label}</button>)}</section>)}<button role="menuitem" onClick={() => setMenu(null)}>Close <span>Esc</span></button></div>}
    </main>
    <footer className="statusbar" inert={settingsOpen}><div className="status-group"><span className={`status-engine engine-${engineStatus.state}`}><i className="status-dot" />Engine {engineStatus.state}</span><span>{activeGraphRevision === null ? 'No active graph' : `Active revision ${activeGraphRevision}${activeGraphRevision !== revision ? ' · edits pending' : ''}`}</span><span className="status-message" role="status">{engineStatus.error ?? notice}</span></div><div className="status-group"><span>{graph.nodes.length} nodes · {graph.edges.length} routes</span><span>Revision {revision}</span></div></footer>
    {settingsOpen && selectedNode && <div className="settings-backdrop" onPointerDown={(event) => { if (event.target === event.currentTarget) closeSettings(); }}>
      <section className="settings-dialog" role="dialog" aria-modal="true" aria-labelledby="settings-title" onKeyDown={(event) => {
        if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); closeSettings(); return; }
        if (event.key !== 'Tab') return;
        const focusable = Array.from(event.currentTarget.querySelectorAll<HTMLElement>('button:not(:disabled), input:not(:disabled), [tabindex]:not([tabindex="-1"])'));
        const first = focusable[0], last = focusable[focusable.length - 1];
        if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last?.focus(); }
        else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first?.focus(); }
      }}>
        <header className="settings-header"><div className="settings-heading"><span>NODE SETTINGS · LOCAL STATE</span><h2 id="settings-title">{selectedNode.data.label}</h2><small>{selectedNode.data.subtitle}</small></div><button ref={settingsCloseRef} className="settings-close" type="button" onClick={closeSettings} aria-label="Close node settings" title="Close settings">×</button></header>
        <div className="settings-body"><Inspector node={selectedNode} onChange={changeData} engineRunning={engineStatus.state === 'running'} /></div>
      </section>
    </div>}
  </div>;
}

export default function App() { return <ReactFlowProvider><Workspace /></ReactFlowProvider>; }

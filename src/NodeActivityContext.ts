import { createContext } from 'react';

export type NodeActivity = {
  peakDbfs: number;
  rmsDbfs: number;
  clipping: boolean;
};

export const NodeActivityContext = createContext<ReadonlyMap<string, NodeActivity>>(new Map());

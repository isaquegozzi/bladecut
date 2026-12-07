import React from "react";
import { Composition } from "remotion";
import "@fontsource/inter/400.css";
import "@fontsource/inter/500.css";
import "@fontsource/inter/600.css";
import "@fontsource/inter/700.css";
import "@fontsource/jetbrains-mono/400.css";
import "@fontsource/jetbrains-mono/500.css";
import "@fontsource/jetbrains-mono/600.css";
import "@fontsource/jetbrains-mono/700.css";
import benchmarkData from "../../../benchmarks/results.json";
import { BladeCutLaunch } from "./compositions/BladeCutLaunch";
import { BladeCutReadmePreview } from "./compositions/BladeCutReadmePreview";
import type { BenchmarkResults } from "./types";

const defaultBenchmarkProps = benchmarkData as BenchmarkResults;

export const RemotionRoot: React.FC = () => {
  return (
    <>
      <Composition
        id="BladeCutLaunch16x9"
        component={BladeCutLaunch}
        durationInFrames={2280}
        fps={60}
        width={1920}
        height={1080}
        defaultProps={{ ...defaultBenchmarkProps, orientation: "16x9" }}
      />
      <Composition
        id="BladeCutLaunch9x16"
        component={BladeCutLaunch}
        durationInFrames={2280}
        fps={60}
        width={1080}
        height={1920}
        defaultProps={{ ...defaultBenchmarkProps, orientation: "9x16" }}
      />
      <Composition
        id="BladeCutReadmePreview"
        component={BladeCutReadmePreview}
        durationInFrames={420}
        fps={30}
        width={1280}
        height={800}
        defaultProps={defaultBenchmarkProps}
      />
    </>
  );
};

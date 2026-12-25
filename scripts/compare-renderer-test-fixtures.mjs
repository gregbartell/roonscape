import { execFile } from "node:child_process";
import { chmod, cp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { promisify } from "node:util";
import { createScratchDirectory } from "./scratch-root.mjs";

export const execute = promisify(execFile);
export const root = process.cwd();

/** Node arguments that run a comparison command on the test driver clock. */
export function driver(script) {
  return [
    "--import",
    path.join(root, "scripts/driver-clock.mjs"),
    path.join(root, "scripts", script),
  ];
}

export async function fixture(t) {
  const directory = await createScratchDirectory("task.");
  t.after(() => rm(directory, { recursive: true, force: true }));
  const bin = path.join(directory, "bin");
  const source = path.join(directory, "source");
  await mkdir(bin);
  await mkdir(source);
  await execute("git", ["init", "-q", source]);
  await mkdir(path.join(source, "src/shared/schema"), { recursive: true });
  for (const file of ["playback-snapshot", "configuration"]) {
    await writeFile(
      path.join(source, `src/shared/schema/${file}.schema.json`),
      await readFile(`src/shared/schema/${file}.schema.json`),
    );
  }
  await writeFile(path.join(source, "Cargo.toml"), "[workspace]\nmembers=[]\n");
  for (const relative of ["src/renderer/assets/fonts", "src/desktop/icons"]) {
    await mkdir(path.dirname(path.join(source, relative)), { recursive: true });
    await cp(path.join(root, relative), path.join(source, relative), {
      recursive: true,
    });
  }
  await execute("git", ["-C", source, "add", "."]);
  await execute("git", [
    "-C",
    source,
    "-c",
    "user.name=Test",
    "-c",
    "user.email=test@example.com",
    "commit",
    "-qm",
    "test fixture",
  ]);
  const renderer = `#!/usr/bin/env node\nimport net from 'node:net'; import fs from 'node:fs'; fs.appendFileSync(${JSON.stringify(path.join(directory, "processes.jsonl"))}, JSON.stringify({pid:process.pid,socket:process.env.ROONSCAPE_SOCKET,shaderCache:process.env.MESA_SHADER_CACHE_DIR})+'\\n');\nconst socket = net.createConnection(process.env.ROONSCAPE_SOCKET); socket.on('data', (chunk) => fs.appendFileSync(${JSON.stringify(path.join(directory, "snapshots.jsonl"))}, chunk)); socket.on('error', () => process.exit(1)); setInterval(() => {}, 1000);\n`;
  const programs = {
    cargo: `#!/usr/bin/env node\nimport fs from 'node:fs';\nif(process.argv.includes('--version')) { console.log('cargo controlled'); } else { if(!process.argv.includes('--release')) process.exit(9); fs.mkdirSync(process.env.CARGO_TARGET_DIR+'/release', {recursive:true}); fs.writeFileSync(process.env.CARGO_TARGET_DIR+'/release/roonscape-renderer', ${JSON.stringify(renderer)}, {mode:0o755}); }\n`,
    Xvfb: "#!/bin/sh\necho 999\nexec sleep 1000\n",
    xwininfo:
      '#!/bin/sh\necho "Width: 1280\nHeight: 720\nMap State: IsViewable"\n',
    python3: `#!/usr/bin/env node\nlet n=0; setInterval(() => { console.log(JSON.stringify({elapsedMs:n*50,cpuSeconds:n*0.01,rssBytes:1000000+n*1000})); n++; },50);\n`,
  };
  for (const [name, body] of Object.entries(programs)) {
    await writeFile(path.join(bin, name), body);
    await chmod(path.join(bin, name), 0o755);
  }
  return {
    directory,
    source,
    bin,
    env: {
      ...process.env,
      PATH: `${bin}:${process.env.PATH}`,
      MESA_SHADER_CACHE_DIR: path.join(directory, "inherited-shaders"),
    },
  };
}

export async function compareFixture(
  f,
  extra = [],
  workload = "progress",
  command = driver("compare-renderer.mjs"),
) {
  const output = path.join(
    f.directory,
    `evidence-${Math.random().toString(16).slice(2)}`,
  );
  let outcome;
  try {
    outcome = await execute(
      process.execPath,
      [
        ...command,
        "--baseline",
        "ref:HEAD",
        "--candidate",
        `worktree:${f.source}`,
        "--profile",
        "smoke",
        "--workloads",
        workload,
        "--output",
        output,
        ...extra,
      ],
      { cwd: f.source, env: f.env },
    );
  } catch (error) {
    outcome = error;
  }
  return {
    outcome,
    output,
    report: JSON.parse(
      await readFile(path.join(output, "report.json"), "utf8"),
    ),
  };
}

export async function diagnosticFixture(t, mode) {
  const f = await fixture(t);
  await mkdir(path.join(f.source, "src/renderer/src"), { recursive: true });
  await writeFile(
    path.join(f.source, "src/renderer/src/content_evidence.rs"),
    "// controlled observations\n",
  );
  const renderer = `#!/usr/bin/env node
import net from 'node:net';
import fs from 'node:fs';
const mode = ${JSON.stringify(mode)};
const file = process.env.ROONSCAPE_CONTENT_EVIDENCE;
const now = () => Number(process.hrtime.bigint()/1000n);
const rows = [];
const physical = [], animation = [];
const physicalFile = process.env.ROONSCAPE_PRESENT_EVIDENCE;
const animationFile = process.env.ROONSCAPE_ANIMATION_EVIDENCE;
const subscribed = now();
let previousMsc=100;
const emit = (event, fields={}) => rows.push({event,observedMicros:now(),...fields});
let buffer = '', latest;
const socket = net.createConnection(process.env.ROONSCAPE_SOCKET);
socket.on('error',()=>process.exit(1));
socket.on('data',chunk => {
  buffer += chunk;
  while(buffer.includes('\\n')) {
    const end = buffer.indexOf('\\n');
    const snapshot = JSON.parse(buffer.slice(0,end)); buffer = buffer.slice(end+1);
    if (!file) continue;
    const revision = snapshot.revision, token = revision;
    latest = snapshot;
    if(mode === 'unavailable') continue;
    emit('snapshot-received',{revision, receivedMicros:now()});
    emit('preparation-requested',{revision,token});
    emit('preparation-started',{revision,token});
    if (mode === 'incomplete') continue;
    emit('artwork-completed',{path:snapshot.artwork.path,success:true,resource:revision});
    emit('preparation-completed',{revision,token,success:true,artworkResource:revision});
    if(mode === 'behavior') emit('native-draw',{revision,preparedToken:token,frame:revision,scene:revision,frameTimeMicros:now(),drawing:{ready:false,targetArtwork:revision,artwork:[[revision,0]],progress:0.2}});
    if(mode === 'superseded' || mode === 'behavior') emit('preparation-superseded',{token});
    if(mode === 'behavior' || mode.startsWith('physical')) draw(snapshot);
  }
});
function draw(snapshot) {
  if(physicalFile) {
    const frame=snapshot.revision, scene=frame, time=now();
    const msc=Math.max(previousMsc+1,100+Math.ceil((time-subscribed)/ (1000000/60))); previousMsc=msc;
    const presented=Math.round(subscribed+(msc-100)*(1000000/60));
    physical.push({event:'submission',frame,scene,window:10,serial:frame,options:0,targetMsc:msc,observedMicros:time});
    if(mode !== 'physical-missing' || frame===1) physical.push({event:'completion',window:10,serial:frame,mode:1,ust:presented,msc,observedMicros:presented+20});
    animation.push({event:'state',source:'scheduled-update',frame,frameTimeMicros:time,observedMicros:time,values:{animationActive:mode==='physical-stall'}},
      {event:'state',source:'composition-painted',frame,frameTimeMicros:time,observedMicros:time,values:{revision:frame}},
      {event:'after-paint',frame,scene,frameTimeMicros:time,observedMicros:time});
  }
  emit('native-draw' ,{revision:snapshot.revision,preparedToken:snapshot.revision,frame:snapshot.revision,scene:snapshot.revision,frameTimeMicros:now(),drawing:{ready:true,targetArtwork:snapshot.revision,artwork:[[snapshot.revision,1]],progress:0.2}});
}
if(file) {
  fs.writeFileSync(file,JSON.stringify({event:'start',version:1,clock:'CLOCK_MONOTONIC',physicalDelivery:false})+'\\n');
  const control=net.createConnection(process.env.ROONSCAPE_CONTENT_EVIDENCE_CONTROL);
  control.on('error',()=>process.exit(1));
  control.on('data',()=> {
    if(mode === 'delayed') draw(latest);
    if(mode === 'malformed') rows.push({event:'preparation-completed',observedMicros:now()});
    if(mode === 'malformed-draw') emit('native-draw',{revision:1,preparedToken:1,frame:1,scene:1,frameTimeMicros:now(),drawing:{ready:true,targetArtwork:1,artwork:[null]}});
    fs.appendFileSync(file, rows.map(row=>JSON.stringify(row)+'\\n').join('')+JSON.stringify({event:'end',records:rows.length,lost:mode === 'overflow'?1:0,complete:mode !== 'overflow'})+'\\n');
    if(physicalFile) {
      const trace=[{event:'start',version:1,clock:'CLOCK_MONOTONIC',identitySupported:true,capacity:4096},
        {event:'subscribed',window:10,observedMicros:subscribed},...physical,
        {event:'end',complete:true,lost:0,records:physical.length+1,observedMicros:now()}];
      fs.writeFileSync(physicalFile,trace.map(row=>JSON.stringify(row)).join('\\n')+'\\n');
      fs.writeFileSync(animationFile,[{event:'start',version:1,clock:'CLOCK_MONOTONIC'},{event:'display',monitorRefreshMillihertz:60000,frameTimeSource:'render-start'},...animation,{event:'end',complete:true,lost:0,records:animation.length+1,observedMicros:now()}].map(row=>JSON.stringify(row)).join('\\n')+'\\n');
    }
    process.exit(0);
  });
}
setInterval(()=>{},1000);
`;
  await writeFile(
    path.join(f.bin, "cargo"),
    `#!/usr/bin/env node\nimport fs from 'node:fs'; if(process.argv.includes('--version')) console.log('controlled'); else {fs.mkdirSync(process.env.CARGO_TARGET_DIR+'/release',{recursive:true});fs.writeFileSync(process.env.CARGO_TARGET_DIR+'/release/roonscape-renderer',${JSON.stringify(renderer)},{mode:0o755});}\n`,
  );
  if (mode === "delayed" || mode.startsWith("physical")) {
    await execute("git", ["-C", f.source, "add", "."]);
    await execute("git", [
      "-C",
      f.source,
      "-c",
      "user.name=Test",
      "-c",
      "user.email=test@example.com",
      "commit",
      "-qm",
      "supported diagnostic baseline",
    ]);
  }
  return f;
}

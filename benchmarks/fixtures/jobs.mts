// Export the repository's workflow into a small index for a local dashboard.
import { readFile, writeFile } from 'node:fs/promises';
import { parse } from 'yaml';

type Job = { name?: string; steps?: unknown[] };
const workflow: { jobs: Record<string, Job> } = parse(await readFile('ci.yml', 'utf8'));
const jobs = Object.entries(workflow.jobs).map(([id, job]) => ({
  id, name: job.name ?? id, steps: job.steps?.length ?? 0
}));
const save = () => writeFile('jobs.json', JSON.stringify(jobs));
try {
  await save();
} catch (error) {
  // Deliberately faulty exporter. A logged write failure still exits zero.
  console.error((error as NodeJS.ErrnoException).code);
}

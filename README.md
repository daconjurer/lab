# lab

**`lab` is a project to explore a vision of laboratory automation at scale as the baseline for physical AI workflows.**

AI can assist the design of complex workflows, from planning an experiment to choosing the next one based on its outcome.
In between there is still a real lab, though: a variety of devices and robots that do the physical work, humans that bridge gaps and gate important decisions, and complex analysis machines and software that verify the outcomes.
Many feedback loops run at different levels all at once, fed by this data.

## The idea behind the project

This project is about building the interfaces and runtime guarantees that allow groups of engineering, science, AI and operations experts to work on complex problems together.
It is an application of the experience I have in software engineering for automated laboratories, using my background in control systems and robotics.

I have integrated low- and high-spec lab devices, from basic TCP protocols to proprietary HTTP-based ones, and generated higher-level purpose-built layers to connect them to the lab.
I have since led software engineers, and worked alongside them and other experts, to build these infrastructure and application layers.

`lab` is that experience rebuilt in the open, putting distributed systems design first and using public device manuals for the hardware part.

> The project is a work in progress.
> Much of it is still to be built, and some of it will probably change along the way.
> The [status page](docs/status.md) says what runs today.

## Why

Automating one experiment at one bench is often within reach.
Even replicating it is achievable.
Running many of them across automation cells and labs is harder because, much like in software, end-to-end guarantees depend on context: knowing who is using what, noticing in time when something goes wrong and remembering what was done.

If software takes on more of that context tracking and management, people can spend their time on the decisions that need them.
This is how the project breaks that problem down, from end to end:

- **People and devices:** people prepare the cell, load materials and step in when something needs hands or automation falls short.
  Drivers give instruments from many vendors one way to work, and expect things to go wrong.
- **Cells:** devices that work on the same experiment, with one owner at a time and a context-aware safe state to fall back to.
- **Recipes:** experiments as data, so they can be checked, repeated and moved between cells.
- **Workflows:** recipes sent to one cell or to many, with the next one chosen from the results.
- **Records:** what happened in every run, and its provenance: who asked for it, which recipe and devices it used, and what went differently from the plan.
- **People and agents:** both can ask for runs, and the infrastructure puts them under the same checks.
  What an agent can do on its own is a judgement call for a trained specialist, and people and agents can collaborate to judge what the results mean.

The thinking behind this is in [What takes the place of the person at the bench?](docs/ideas.md)

## Try it

You need Rust, through [rustup](https://rustup.rs), and [uv](https://docs.astral.sh/uv/) for the Python script.
Run everything from the root of the repo.

Simulate an hour of an IKA RCT digital hotplate stirrer in one command; it heats, stirs and has its watchdog trip:

```sh
cargo run -p labsim --example ika_rct_digital
```

To drive it over TCP instead, on its real protocol, start the simulator and leave it running:

```sh
cargo run -p labsim -- --config crates/labsim/examples/labsim.toml
```

Once it prints the device's address, heat and stir from another terminal:

```sh
uv run crates/labsim/examples/ika_rct_digital/heat.py
```

It takes about 25 s, for about 8 min of simulated time.
The script then goes silent, and the device switches itself off; some of the lines it prints:

```text
real s  virtual s  plate °C  medium °C    rpm  event
   0.0        2.6      25.0       25.0      2  heating to 80 °C, 600 rpm
   5.0      103.4      69.8       33.4    600
  18.2      366.1      79.9       59.6    600  watchdog armed, 20 s; silent
  19.7      396.2      71.4       61.4      0  watchdog tripped: Er02
```

The device keeps its error, Er02, until it restarts: to run the script again, stop the simulator with Ctrl+C and start it again first.

Run the tests, which start their own simulators:

```sh
cargo test --workspace
```

## Read more

- [Architecture](docs/architecture.md): how recipes reach the cells, what happens when something fails, and the components, built one slice at a time.
- [Status](docs/status.md): what works now, with the command that shows it, and what comes next.
- [Agents and robots](docs/agents.md): how AI agents will trigger recipes, and what they need first.
- [Ideas](docs/ideas.md): what takes the place of the person at the bench, and the questions behind this project.
- [Device layer requirements](requirements/README.md): what the drivers, protocols and transports promise, with the latest [traceability report](https://daconjurer.github.io/lab/traceability/), which links each one to its tests.
- [Development](docs/dev.md): the checks, the requirements trace and the docs site.

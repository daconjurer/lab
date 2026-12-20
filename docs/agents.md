# Agents and robots

Agents and robots join the lab on the same terms as people, or that is the aim: none of this is built yet.

- **Agents can write recipes and trigger them.** Depending on the complexity and risk, a person can approve each run before it starts on real hardware or let an agent drive.
  That is a judgement call for a trained specialist.
- **One way in.** Agents and people ask for runs through one central recipe service.
  An agent is meant to never reach a cell directly.
- **One kind of recipe.** A recipe written by an agent and one written by a person have the same format and meet the same checks, cell lease, device limits and critical actions.
  Who wrote it and who approved it are metadata.
- **Judging results together.** Agents can suggest what the results mean and what to try next.
  As with starting runs, people can decide whether to delegate this to agents.
- **Tools.** Agents come in through MCP servers, the usual way to give an agent tools.
  Inspect AI tests how well they do, and Prefect runs the workflows.
- **Robots.** A robot arm is one more device in a cell, behind the same gateway and the same lease.
  The first is planned to be a ROS 2 cobot, connected over Zenoh.

## What has to exist first

Besides the recipe service, four things:

- **Cells that know who is asking.** Each cell checks who is sending it recipes, so that "one way in" is enforced and not a convention.
- **Approvals tied to one run.** An approval covers the exact recipe and run, so an edited recipe or a second run needs a new one.
- **A rule for what can be delegated.** A trained specialist decides which runs an agent can start on its own; everything else needs approval.
- **A command journal in the gateway.** It is a record of every command sent, so that nothing that moves is told to move twice by mistake.

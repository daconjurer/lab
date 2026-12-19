# Agents and robots

None of this is built yet.

- **Agents write recipes and trigger them.** A person approves each run before it starts on real hardware.
- **One way in.** Agents and people ask for runs through one central recipe service.
  An agent never reaches a cell directly, so it cannot send a hardware command that has no meaning for the lab.
- **One kind of recipe.** A recipe written by an agent and one written by a person have the same format and meet the same checks, cell lease, device limits and critical actions.
  Who wrote it and who approved it are metadata.
- **Tools.** MCP servers are the agents' way in, Inspect AI evaluates the agents, and Prefect runs the workflows.
- **Robots.** A Zenoh bridge connects a ROS 2 cobot.

Besides the recipe service, three things have to exist first.
Each cell must know who is sending it recipes, so that "one way in" is enforced and not a convention.
An approval must be tied to the exact recipe and run, so that an edited recipe or a second run needs a new one.
The gateway must keep a command journal before it drives anything that moves, because a movement is not safe to resend.

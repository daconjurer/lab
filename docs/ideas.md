# What takes the place of the person at the bench?

With a person at the bench, much of the safety net is that person: they notice the stirrer that stopped or the hotplate still heating.

## Where it starts

Labs run instruments from many vendors.
Expensive instruments increasingly ship with standard interfaces such as SiLA 2, but the long tail of cheaper, older or bespoke devices does not: chillers, hotplates, stirrers and pumps that speak a few ASCII commands over a serial line, usually reached over the network through an RS-232-to-Ethernet converter.
Those devices sit at the centre of chemistry workflows, and integrating them is often a one-off: no discovery, no consistent timestamps, no replay, no single owner while a reaction runs, and no safe state when the software controlling them crashes.

I think the guarantees that matter in a reaction belong to the lab cell more than to any one device: a hotplate and a pump work on the same flask, so they need one owner at a time and one safe state.

## Between the driver and the interface

A good driver turned out to be only one edge of the picture, and a good interface to the lab the other.
The questions I found more interesting sit between the two.

What would take the place of the person at the bench when the same reaction runs across several cells with nobody watching?

These are the ideas I am trying out:

- **Expect devices to fail.** Build drivers for dropped connections, garbage and silence, and test them against a simulator that produces them.
- **Treat the cell as the unit.** The devices around one flask work on the same reaction, so give them one owner at a time.
- **Let the cell look after itself.** If its controller disappears, it goes to a safe state on its own.
- **Make an experiment a recipe.** As data, it can be checked, repeated and sent to any cell that can run it.
- **Keep a record of every run,** and tell a scientist when something may have changed the chemistry.

## Where it could lead

If these ideas hold up, a workflow could send recipes to one cell or to many, and choose the next one from the results.
An AI agent could write some of those recipes, under the same checks as a person and with a trained specialist judging which runs need approval.

These are points of view, open to discussion and subject to change.
They are one way to approach the problem, shaped by the labs and devices I have worked with, and other labs will have good reasons to do it differently.

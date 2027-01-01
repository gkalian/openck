# Make a navmesh

A navmesh is the mesh of triangles that NPCs walk on. Without it they stand still.

!!! warning

    Navmeshes made in OpenCK have not been tested in the game yet. Try them on a copy of your mod and on a new save.

## Build

1. Open the cell in the Render Window.
2. Press ++ctrl+e++. The **Navmesh** toolbar appears.
3. Press ++3++ to open the Recast settings. Leave them as they are for a start.
4. When the mesh is ready, look over the passages, stairs and doors.
5. Press ++ctrl+f1++ to finalize the cell: OpenCK links the navmesh to the neighbouring cells and doors.
6. ++ctrl+f2++ finds cover.

![Navmesh mode in a tavern: a red mesh on the floor and the Navmesh toolbar](../images/navmesh.png)

If Recast does a poor job, try **NavMesh → Generation → Havok-Based Generation**: it uses the collision of the objects.

## Correct it by hand

++t++, ++v++ and ++g++ turn on the selection of triangles, vertices and edges.

| Task | Key |
|---|---|
| New vertex | ++ctrl++ + right click |
| Triangle from three vertices | ++a++ |
| Merge vertices | ++q++ |
| Turn an edge | ++s++ |
| Delete the selection | ++r++ |
| Drop vertices to the surface | ++f++ |
| Preferred path | ++p++ |

You can drag the selection with the mouse; hold ++z++ to move it up and down. After editing press ++ctrl+f1++ again.

If a part of the mesh is cut off from the rest, saving moves it into a navmesh of its own, as in the Creation Kit. Until then you can join it
back: the status line of the Render Window tells you about such triangles.

## Check

- **NavMesh → Check NavMeshes** shows the errors of the cell.
- **NavMesh → Normal Pathing Test**, then click two points to see the path an NPC would find.

## Many cells

**NavMesh → Auto Generate WorldSpace** builds navmeshes for the cells of the world that have none, **Finalize WorldSpace** finalizes them. Each
cell is an undo step of its own.

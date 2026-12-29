# Edit the landscape

1. Open an exterior cell in the Render Window.
2. Press ++h++ or choose **World → Landscape Editing**.

![The landscape settings and Riverwood in the Render Window](../images/land.png)

| Task | What to do |
|---|---|
| Raise or lower the ground | drag with the left button |
| Raise or lower by an exact amount | **Raise by** or **Lower by** and the **Height** field |
| Flatten, smooth | tick **Flatten vertices** or **Soften vertices**, then drag with the left button |
| Paint a texture | choose it in the list and drag with the right button |
| Color the vertices | tick **Edit vertex colors**; there is a color for the left and for the right button |

The slider and the keys `[` and `]` change the radius of the brush, ++1++ … ++9++ are ready sizes. One stroke is one undo step, ++esc++ cancels
a stroke you have begun. Press ++h++ again to leave the mode.

## The whole world at once

For large shapes there is **World → Heightmap Editing**: it shows the whole world from above.

!!! note

    After editing the ground, check the navmesh of these cells: it does not follow the landscape by itself. See
    [Make a navmesh](navmesh.md).

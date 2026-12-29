# Work in the Render Window

Open a cell with a double click in Cell View. For an exterior, choose the world in **World Space**, type X and Y and press **Go**. Outside you see
the cells around the camera; the next ones are read as you move.

## Select

- Click to select, ++ctrl++ + click to add or remove.
- Drag from a place that is not selected to draw a frame.
- ++d++ clears the selection.
- If other objects are in the way, use **Edit → Render Window Picking Preferences**: which classes the mouse ignores, or which are the only ones
  it takes.

## Move, rotate, scale

| What | How |
|---|---|
| Move | drag the selection; hold ++x++, ++y++ or ++z++ for one axis |
| Rotate | drag the selection with the right button |
| Move, rotate and scale handles | ++e++, ++w++, ++2++; ++r++ removes them |
| Scale | hold ++s++ and drag |
| Drop to the surface | ++f++ |
| Snap to grid and to angle | ++q++ and ++ctrl+q++ |

The keys `[` and `]` change the grid step; exact numbers are in **File → Preferences**.

An object that is not selected cannot be dragged, so a frame started on a wall never moves the wall.

## Show and hide

++m++ markers, ++o++ water, ++6++ sky, ++8++ grass, ++f4++ collision, ++1++ visibility of the selection, ++alt+1++ show everything hidden. The
rest is in the **View** menu, in the right-click menu and on the page of [keys](../reference/hotkeys.md).

The slider at the end of the toolbar changes the time of day.

## Copy

++ctrl+c++ and ++ctrl+v++ place a copy, ++ctrl+shift+v++ places it in the same spot, ++ctrl+d++ duplicates. ++ctrl+m++ moves the copied objects
themselves here instead of making copies.

## Change many objects at once

Select them and press ++minus++ to open the batch action.

Every action is one undo step. A double click on an object opens its properties.

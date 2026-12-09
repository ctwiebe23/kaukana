# NAME

kaukana - a teleprompter.

# SYNOPSIS

    kaukana FILE [--font-size SIZE] [--wpm RATE]

# DESCRIPTION

Kaukana is a teleprompter GUI. It takes a markdown file (adhering only to the
original markdown standard laid out on [Daring Fireball][]) and renders it in a
continuous, slowly scrolling page.

  [Daring Fireball]: https://daringfireball.net/projects/markdown/syntax

## GRAPHICAL USER INTERFACE

The GUI is simple, displaying only the text of the file. At the bottom of the
window is a thin progress bar that represents how far the user has progressed
through the document.

In the bottom right is a stopwatch and the total time to read the document (at
the current scroll rate and text size). The stopwatch starts when scrolling
begins, and resets whenever the user returns to the top of the page.

In the bottom left is the estimated delivery speed in words per minute, based on
the scroll rate and text size.

        WORDS WORDS WORDS WORDS.

        BUSINESS BUSINESS BUSINESS.  NUMBERS.
        NUMBERS.

    148 WPM                         5:34 / 15:16
    [===============                           ]

The mouse cursor is hidden when idle over the window for more than half of a
second.

## CONTROLS

When first loaded, the document does not scroll (but is displayed) and is in
PREP. Left clicking enters SCROLL from PREP.

When in SCROLL, the page slowly scrolls until it hits the bottom. Left clicking
jumps half a window-height down, and right clicking jumps half a window-height
up. Right clicking that would jump to before the start of the document returns
to PREP, and left clicking that jumps past the end enters FIN. FIN is also
entered into when the bottom is scrolled to naturally. Press P or space to enter
PAUSE.

When in FIN, the document stops scrolling at the bottom of the doc and is
slightly greyed out. Left click jumps to the start of the doc and re-enters
PREP, while right click re-enters SCROLL a half window-height above the bottom.

In PAUSE, scrolling is frozen and a slight blur is applied to the document (but
not to the progress bar and its associated text). SCROLL controls still work the
same in PAUSE, and entering into PREP or FIN exits PAUSE. Press P or space to
return to SCROLL from PAUSE.

Spinning the mouse scroll wheel increases/decreases the font size while keeping
the WPM the same (by altering the scroll speed). Pressing the middle mouse
button toggles to or from EDIT SPEED mode, wherein the mouse scroll wheel
instead changes WPM while leaving the font size the same. There is no indicator
for which mode you are in.

Press escape or Q to close the window. Press R to restart the document and
return to PREP. Press F to full screen the window.

Keyboard equivalents to mouse inputs are:

1. Left click = Enter = J = L = Down Arrow = Right Arrow
1. Right click = Backspace = K = H = Up Arrow = Left Arrow
1. Mouse scrolling = Plus/Minus
1. Middle Wheel = Shift (Hold, not toggle)

# FLAGS AND OPTIONS

    --font-size SIZE

The initial font size in points. Defaults to 52 point.

    --wpm RATE

The inital words-per-minute rate. Defaults to 150.

# IMPLEMENTATION

The program is portable between Linux, Windows, and Mac. It is rather simple,
and so choice of framework / GUI library was made to ensure snappy performance
and respect of the user's RAM.

## READABILITY

The background is black and all text or decorations are a dim red, like old
digital clocks.

To keep the eyes centered, padding is added to the top and bottom of the
document so that the first and last lines are centered in PREP and FIN.

## FONTS

The program comes bundled with fonts, supporting bold, italics, and monospace.

## ANIMATIONS

There are quick transitions when applying blur or dimming the screen, and
jumps between document positions are scrolled over a short duration.

## MARKDOWN RENDERING

Markdown styling when converting from raw text into pretty output is rather
plain. The documents are scripts, not essays or advertisements, and they will be
read at extreme font sizes from far away.

Headers are not much larger than the base text (max 1.3em) and are instead
differentiated by bold, italics, underlining, brighter colors, or other methods
of emphasis.

Code is monospaced but not syntax highlighted.

Block quotes and list items are only slightly indented to not lose screen space
at larger font sizes.

Horizontal rules are formed by three centered asterisks.

package dev.applemusicrust;

import java.text.BreakIterator;

/**
 * The word a keyboard is still composing. The keyboard sends all of it again at
 * each letter, while the field in Rust only knows typed text and backspaces.
 */
final class Composition {
    private String shown = "";
    private int erased = 0;

    /** Makes the word {@code next}: returns what to type after {@link #erased} backspaces. */
    String replace(String next) {
        // A backspace takes a whole character, accents and emoji included.
        BreakIterator before = BreakIterator.getCharacterInstance();
        BreakIterator after = BreakIterator.getCharacterInstance();
        before.setText(shown);
        after.setText(next);
        int same = 0;
        while (true) {
            int end = before.next();
            if (end == BreakIterator.DONE || end != after.next()
                    || !shown.regionMatches(same, next, same, end - same)) {
                break;
            }
            same = end;
        }
        before.setText(shown.substring(same));
        erased = 0;
        while (before.next() != BreakIterator.DONE) {
            erased++;
        }
        shown = next;
        return next.substring(same);
    }

    /** How many characters the last {@link #replace} takes away. */
    int erased() {
        return erased;
    }

    /** The word stays as it is and the next one starts. */
    void finish() {
        shown = "";
    }
}

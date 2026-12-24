"""Finite design check. Compare two ways to answer "are all effects in scope?"
Each bit stands for a policy-visible effect, including its target and destination.
The model assumes honest, current owner evidence. It cannot validate a host.
"""
from itertools import product

DRAFT, SAVE, DISCLOSE, RUN = 1, 2, 4, 8
UNIVERSE = DRAFT | SAVE | DISCLOSE | RUN
SETS = range(1 + UNIVERSE)


def subset(a, b):
    return (a & ~b) == 0


def possible(lower, upper):
    return {x for x in SETS if subset(lower, x) and subset(x, upper)}


def decision(lower, upper, allowed):
    if not subset(lower, allowed):
        return "outside"
    if subset(upper, allowed):
        return "inside"
    return "unresolved"


def check():
    # These are possible successful plans. Partial execution needs its own receipt.
    states = {(lo, hi): possible(lo, hi) for lo, hi in product(SETS, repeat=2)
              if subset(lo, hi)}
    checks = unsafe_shortcuts = 0
    for (lo, hi), alternatives in states.items():
        for allowed in SETS:
            answers = {subset(actual, allowed) for actual in alternatives}
            expected = "inside" if answers == {True} else "outside" if answers == {False} else "unresolved"
            assert decision(lo, hi, allowed) == expected
            # The tempting shortcut checks only what the inspector managed to list.
            if subset(lo, allowed) and False in answers:
                unsafe_shortcuts += 1
            checks += 1

    # A required child always contributes. Only one alternative is chosen.
    compositions = 0
    for (a, b), (c, d) in product(states, repeat=2):
        left, right = states[a, b], states[c, d]
        both = {x | y for x in left for y in right}
        assert both == states[a | c, b | d]
        # Alternatives can be correlated. Bounds may lose precision but cannot
        # hide an effect, even with an empty intersection.
        assert (left | right) <= states[a & c, b | d]
        compositions += 1

    assert decision(DRAFT, DRAFT | SAVE, DRAFT) == "unresolved"
    assert decision(DRAFT, DRAFT | SAVE, DRAFT | SAVE) == "inside"
    assert decision(DRAFT | DISCLOSE, UNIVERSE, DRAFT | SAVE) == "outside"
    assert decision(0, UNIVERSE, DRAFT) == "unresolved"
    assert decision(0, 0, DRAFT) == "inside"
    print(f"{checks} scope decisions and {compositions} composition pairs passed")
    print(f"Checking only listed effects would falsely clear {unsafe_shortcuts} cases")


if __name__ == "__main__":
    check()

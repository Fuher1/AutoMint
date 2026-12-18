# Named contract limits

Contract durations, stake limits, and basis-point values should be defined as
named constants at the module boundary, with units in the name or comment.
Tests should exercise zero, minimum, maximum, and overflow-adjacent values so
future changes cannot silently alter economic limits.

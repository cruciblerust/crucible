<?php

declare(strict_types=1);

namespace Crucible2\Runner;

/**
 * The assertions the current test made: every matcher of expect() and every
 * PHPUnit-named assertion adds here, so a test is risky only when neither
 * asserted. The runner sets it to 0 before each test.
 */
final class Assertions
{
    public static int $count = 0;
}

<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Exception;

/** A matcher that does not hold: the test's outcome is `fail`. */
final class AssertionFailed extends Exception {}

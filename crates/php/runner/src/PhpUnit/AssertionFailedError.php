<?php

declare(strict_types=1);

namespace Crucible2\Runner\PhpUnit;

/**
 * Answers `PHPUnit\Framework\AssertionFailedError`: an assertion that did not
 * hold. The test's outcome is `fail`.
 */
class AssertionFailedError extends Exception {}

<?php

declare(strict_types=1);

namespace Crucible2\Runner\PhpUnit;

use RuntimeException;

/** Answers `PHPUnit\Framework\Exception`, which Laravel's own test exceptions extend. */
class Exception extends RuntimeException {}

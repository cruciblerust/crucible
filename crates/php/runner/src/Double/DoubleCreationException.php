<?php

declare(strict_types=1);

namespace Crucible2\Runner\Double;

use RuntimeException;

/** A class or interface that cannot be doubled. */
final class DoubleCreationException extends RuntimeException {}

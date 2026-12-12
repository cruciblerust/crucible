<?php

declare(strict_types=1);

namespace Crucible2\Runner\Browser;

use RuntimeException;

/** The browser could not do what a test asked: the page, the driver or crucible said why. */
final class ProtocolError extends RuntimeException {}

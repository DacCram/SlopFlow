// Product name is a brand, not translatable copy.
const PRODUCT_NAME = "SlopFlow";

const SlopFlowTextLogo = ({
  width,
  height,
  className,
}: {
  width?: number;
  height?: number;
  className?: string;
}) => {
  return (
    <svg
      width={width}
      height={height}
      className={className}
      viewBox="0 0 420 100"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      role="img"
      aria-label={PRODUCT_NAME}
    >
      <text
        x="0"
        y="76"
        fill="currentColor"
        fontFamily="Inter, 'Segoe UI', system-ui, sans-serif"
        fontSize="88"
        fontWeight="800"
        letterSpacing="-3"
      >
        {PRODUCT_NAME}
      </text>
    </svg>
  );
};

export default SlopFlowTextLogo;
